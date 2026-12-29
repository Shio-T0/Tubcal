//! Exercise the real Slint callbacks on an isolated profile, without creating
//! a window on the user's display or contacting public providers.
use super::*;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{EventLoopProxy, Platform, WindowAdapter};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

#[derive(Clone)]
struct Headless(Sender<Box<dyn FnOnce() + Send>>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(self.clone()))
    }
}

impl EventLoopProxy for Headless {
    fn invoke_from_event_loop(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), slint::EventLoopError> {
        self.0.send(job).map_err(|_| slint::EventLoopError::EventLoopTerminated)
    }

    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
}

/// Stands in for the P2P module: it reads a link, and starts nothing.
struct Peers;

impl crate::backend::movie::Peers for Peers {
    fn content_id(&self, hash: &str) -> Option<String> {
        (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    }
    fn open(&self, _: &crate::backend::Backend, _: crate::backend::movie::PeerSource) -> (std::sync::Arc<dyn crate::backend::movie::Transfer>, crate::backend::movie::Opener) {
        unreachable!("a test started a transfer")
    }
    fn set_off(&self, _: bool) {}
}

pub fn peers() {
    crate::backend::movie::set_peers(Some(std::sync::Arc::new(Peers)));
}

#[test]
fn catalogue_workflow() {
    // The film store, UI and event loop are process globals. Set the state
    // directory only in this test's child process.
    if std::env::var_os("TUBCAL_TEST_FILM_PROFILE").is_none() {
        let dir = std::env::temp_dir().join(format!("tubcal-films-profile-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "films::catalogue_test::catalogue_workflow"])
            .env("TUBCAL_TEST_FILM_PROFILE", &dir)
            .env("XDG_STATE_HOME", &dir)
            .env("XDG_CACHE_HOME", &dir)
            .env_remove("TUBCAL_MOVIE_API_URL")
            .env_remove("TUBCAL_STREMIO_ADDON_URL")
            .env_remove("TUBCAL_MOVIES_FILE")
            .env_remove("TUBCAL_PRIVATE")
            .status()
            .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(result.success());
        return;
    }
    let dir = std::path::PathBuf::from(std::env::var_os("TUBCAL_TEST_FILM_PROFILE").unwrap());
    assert_eq!(crate::local::state_dir(), dir.join("tubcal"));
    let file = dir.join("movies.json");
    std::fs::write(&file, br#"[
        {"imdb_id":"tt0000001","title":"First Film","year":"2000","genres":["drama"],
         "streams":[{"url":"https://example.org/first.mp4","quality":"1080p","language":"pt"}]},
        {"imdb_id":"tt0000002","title":"Second Film","year":2010,"runtime":90,"genres":["comedy"],"synopsis":"A test.","trailer":"https://youtu.be/0123456789A",
         "torrents":{"en":{"720p":{"url":"magnet:?xt=urn:btih:0123456789012345678901234567890123456789","seed":12,"peer":4,"provider":"Studio","filesize":"1 GB"}}}}
    ]"#).unwrap();
    let (sender, jobs) = channel();
    slint::platform::set_platform(Box::new(Headless(sender))).unwrap();
    crate::devtools::stage(Box::new(crate::It));
    // the P2P module isn't in this test, so what reads its links is stood in for
    peers();
    let app = crate::ui();
    let wait = |busy: &dyn Fn() -> bool| {
        while busy() {
            jobs.recv_timeout(Duration::from_secs(5)).unwrap()();
        }
    };
    let prefs = app.global::<crate::FilmPrefs>();
    store::set_view("stremio", "https://example.org/manifest.json");
    prefs::settings_shown();
    assert_eq!(prefs.get_stremio_addon(), "https://example.org/manifest.json");
    prefs.invoke_save_stremio("http://127.0.0.1/manifest.json".into());
    wait(&|| prefs.get_checking_stremio());
    assert_eq!(store::view("stremio"), "https://example.org/manifest.json");
    prefs.invoke_save_stremio("".into());
    wait(&|| prefs.get_checking_stremio());
    assert!(store::view("stremio").is_empty());
    prefs.invoke_save_catalogue(file.to_string_lossy().as_ref().into());
    wait(&|| prefs.get_checking_catalogue());
    let f = fl();
    let trending = movie_api::trending().unwrap();
    remember_films(&trending);
    with(|d| d.trending = trending);
    lists::catalogue_ready();
    lay_tonight();
    assert_eq!(f.get_trending().row_count(), 2);
    f.invoke_browse_catalogue();
    wait(&|| f.get_find_loading());
    assert_eq!(f.get_found().row_count(), 2);
    f.invoke_toggle_genre("comedy".into());
    wait(&|| f.get_find_loading());
    assert_eq!(f.get_found().row_count(), 1);
    f.invoke_search("First".into());
    f.invoke_search("Second".into());
    wait(&|| f.get_find_loading());
    let row = f.get_found().row_data(0).unwrap();
    assert_eq!(row.title, "Second Film");
    f.invoke_open(row.id);
    let view = app.global::<crate::FilmView>();
    wait(&|| view.get_loading());
    assert_eq!(view.get_overview(), "A test.");
    assert_eq!(view.get_film().minutes, 90);
    let stream = view.get_sources().row_data(0).unwrap();
    assert_eq!(stream.kind, "p2p");
    assert_eq!(stream.title, "Peer-to-peer · EN · 720p");
    assert_eq!(stream.note, "Studio · 1 GB · 12 seeds · 4 peers");
    assert_eq!(stream.key, "stream:0");
    assert!(view.get_has_p2p() && view.get_best().is_empty());
    assert!(view.get_show_watch());
    assert_eq!(view.get_stream_choices().row_data(0).unwrap().label, "720p · EN · P2P");
    assert_eq!(view.get_sources().row_data(1).unwrap().kind, "trailer");
    // The preference applies to already displayed sources and survives reload.
    assert!(!prefs.get_disable_p2p());
    prefs.invoke_set_disable_p2p(true);
    assert!(prefs.get_disable_p2p());
    assert!(!view.get_has_p2p());
    assert_eq!(view.get_stream_choices().row_count(), 0);
    assert_eq!(view.get_sources().row_data(0).unwrap().kind, "trailer");
    let data: store::Data = serde_json::from_slice(&std::fs::read(crate::local::state_dir().join("films.json")).unwrap()).unwrap();
    assert!(data.disable_p2p);
    title::show(-2, false);
    wait(&|| view.get_loading() || view.get_sources_loading());
    assert!(!view.get_has_p2p());
    title::bind_provider(|_, allow_yts| {
        assert!(!allow_yts);
        movie_api::stremio::results(&serde_json::json!({"streams":[{"name":"720p", "infoHash":"a".repeat(40)}]}))
    });
    view.invoke_find_streams();
    wait(&|| view.get_sources_loading());
    assert!(view.get_not_here().contains("P2P is turned off"));
    assert!(view.get_stremio_key().is_empty());
    title::bind_provider(|_, allow_yts| {
        assert!(!allow_yts);
        movie_api::stremio::results(&serde_json::json!({"streams":[
            {"name":"4K", "infoHash":"b".repeat(40)},
            {"name":"1080p", "url":"https://example.org/film.m3u8"}
        ]}))
    });
    view.invoke_find_streams();
    wait(&|| view.get_sources_loading());
    assert_eq!(view.get_stream_choices().row_count(), 1);
    assert_eq!(view.get_stream_choices().row_data(0).unwrap().label, "1080p");
    assert!(!view.get_stremio_key().is_empty());
    prefs.invoke_set_disable_p2p(false);
    title::show(-2, false);
    wait(&|| view.get_loading() || view.get_sources_loading());
    assert!(view.get_has_p2p());
    // Matching the file requires a year as well as a title. The existing
    // Wikidata match is preserved.
    let local = store::Local { path: file.to_string_lossy().into(), title: "Second Film".into(), year: 1975, id: 21, ..Default::default() };
    store::change(|d| d.files.push(local));
    assert!(library::files_for(-2).is_empty());
    store::change(|d| d.files[0].year = 2010);
    assert_eq!(library::files_for(-2)[0].id, 21);
    assert_eq!(library::files_for(21).len(), 1);
    view.invoke_toggle_list();
    assert!(store::listed(-2));
    assert_eq!(store::brief(-2).unwrap().title, "Second Film");
    view.invoke_rate(8);
    assert_eq!(my_rating(-2), 8.0);
    let item = saved_item(&known_or_brief(-2));
    assert!(!item.to_string().contains("magnet:"));
    assert_eq!(item["id"], "imdb:film:tt0000002");
    watch::progress(&item, 123.0, 5400.0);
    assert_eq!(watch::start_at(-2), 121.0);
    view.invoke_mark_seen();
    assert!(store::watched(-2));
    assert!(!store::listed(-2));
    nav::go("films-list:diary");
    assert_eq!(f.get_diary().row_count(), 1);
    assert!(open_saved(&item));
    assert_eq!(nav::current(), "film:-2");
    f.invoke_open(-1);
    wait(&|| view.get_loading());
    assert!(!view.get_has_p2p());
    assert_eq!(view.get_sources().row_data(0).unwrap().kind, "stream");
    assert_eq!(view.get_best(), "stream:0");
    assert_eq!(view.get_play_note(), "Stream · PT · 1080p");
    assert_eq!(view.get_stream_choices().row_data(0).unwrap().label, "1080p · PT");

    // Interstellar opened from Wikipedia should offer provider lookup even
    // with a trailer and no matching record in the selected catalogue.
    wiki::put(
        "wd:https://www.wikidata.org/w/api.php?action=wbgetentities&ids=Q13417189&props=labels%7Cdescriptions%7Cclaims%7Csitelinks&languages=en&sitefilter=enwiki&format=json&formatversion=2",
        &serde_json::json!({"entities":{"Q13417189":{
            "labels":{"en":{"value":"Interstellar"}},
            "claims":{
                "P345":[{"rank":"normal","mainsnak":{"datavalue":{"value":"tt0816692"}}}],
                "P1651":[{"rank":"normal","mainsnak":{"datavalue":{"value":"F6TU69adAzE"}}}]
            }
        }}}),
    );
    title::bind_provider(|_, _| Err("Provider unavailable.".into()));
    f.invoke_open(13417189);
    wait(&|| view.get_loading() || view.get_sources_loading());
    assert_eq!(view.get_film().title, "Interstellar");
    assert!(view.get_can_find_streams() && !view.get_has_p2p());
    assert!(view.get_show_watch());
    assert_eq!(view.get_stream_choices().row_count(), 0);
    assert!(view.get_not_here().contains("no entry"));
    assert_eq!(view.get_sources().row_data(0).unwrap().kind, "trailer");
    view.invoke_find_streams();
    wait(&|| view.get_sources_loading());
    assert_eq!(view.get_not_here(), "Provider unavailable.");
    assert_eq!(view.get_sources().row_count(), 1);
    title::bind_provider(|id, allow_yts| {
        assert!(allow_yts);
        let response = serde_json::json!({"status":"ok","data":{"movies":[{
            "imdb_code":"tt0816692", "language":"English",
            "torrents":[
                {"quality":"720p","hash":"0123456789012345678901234567890123456789"},
                {"quality":"1080p","hash":"a".repeat(40),"video_codec":"x265"},
                {"quality":"1080p","hash":"b".repeat(40),"video_codec":"x264"}
            ]
        }]}});
        movie_api::lookup_providers(
            &movie_api::imdb(id).unwrap(),
            "",
            || allow_yts,
            |url, _| {
                if url.ends_with("/stream/movie/tt0816692.json") { Ok(serde_json::json!({"streams":[]})) } else { Ok(response.clone()) }
            },
        )
    });
    // Click through the real Watch dropdown. Intercept playback before the
    // player so the fixture never starts public peer discovery.
    use slint::platform::{PointerEventButton, WindowEvent};
    tubcal_core::ui().global::<crate::AppState>().set_ready(true);
    app.show().unwrap();
    let window = app.window();
    window.set_size(slint::LogicalSize::new(1440., 1080.));
    let click = |x, y| {
        slint::platform::update_timers_and_animations();
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let played = Rc::new(std::cell::RefCell::new(String::new()));
    let chosen = Rc::clone(&played);
    view.on_play(move |key| *chosen.borrow_mut() = key.to_string());
    click(1227., 647.);
    assert!(view.get_sources_loading());
    view.invoke_find_streams();
    wait(&|| view.get_sources_loading());
    assert_eq!(view.get_sources().row_count(), 4);
    assert_eq!(view.get_sources().row_data(0).unwrap().kind, "p2p");
    assert_eq!(view.get_sources().row_data(3).unwrap().kind, "trailer");
    let choices = view.get_stream_choices();
    assert_eq!(choices.row_count(), 3);
    assert_eq!(choices.row_data(0).unwrap().label, "1080p · EN · P2P");
    assert_eq!(choices.row_data(0).unwrap().note, "YTS · x265");
    assert_eq!(choices.row_data(1).unwrap().note, "YTS · x264");
    assert_eq!(choices.row_data(2).unwrap().label, "720p · EN · P2P");
    for (i, c) in choices.iter().enumerate() {
        assert_eq!(c.key, view.get_sources().row_data(i).unwrap().key);
    }
    assert!(view.get_has_p2p() && view.get_best().is_empty());
    assert!(view.get_stream_notice().contains("Public Domain Movies"));
    slint::platform::update_timers_and_animations();
    assert!(played.borrow().is_empty());
    click(1150., 830.);
    assert_eq!(&*played.borrow(), "stream:1");

    // Watch retries Stremio even with YTS on the page. A playable answer
    // starts once without another click and replaces only the YTS rows.
    played.borrow_mut().clear();
    title::bind_provider(|id, allow_yts| {
        assert_eq!(id, -816692);
        assert!(!allow_yts);
        movie_api::stremio::results(&serde_json::json!({"streams":[
            {"name":"720p", "infoHash":"a".repeat(40), "fileIdx":0}
        ]}))
    });
    click(1227., 647.);
    assert!(view.get_sources_loading());
    wait(&|| view.get_sources_loading());
    slint::platform::update_timers_and_animations();
    assert_eq!(&*played.borrow(), "stream:stremio:0");
    assert!(view.get_stream_notice().is_empty());
    assert_eq!(view.get_stream_choices().row_count(), 1);
    assert_eq!(view.get_sources().row_data(1).unwrap().kind, "trailer");
    played.borrow_mut().clear();
    click(1227., 647.);
    assert!(!view.get_sources_loading());
    assert_eq!(&*played.borrow(), "stream:stremio:0");
    played.borrow_mut().clear();
    click(1347., 647.);
    slint::platform::update_timers_and_animations();
    assert!(played.borrow().is_empty());
    click(1150., 743.);
    assert_eq!(&*played.borrow(), "stream:stremio:0");

    // Dismiss a pending lookup before the event loop delivers its result.
    played.borrow_mut().clear();
    title::show(13417189, true);
    wait(&|| view.get_loading() || view.get_sources_loading());
    title::bind_provider(|_, _| movie_api::stremio::results(&serde_json::json!({"streams":[{"url":"https://example.org/film.mp4","name":"1080p"}]})));
    click(1227., 647.);
    assert!(view.get_sources_loading());
    click(800., 520.);
    wait(&|| view.get_sources_loading());
    slint::platform::update_timers_and_animations();
    assert!(!view.get_stremio_key().is_empty());
    assert!(played.borrow().is_empty());

    // The arrow can also perform the first lookup without starting playback.
    title::show(13417189, true);
    wait(&|| view.get_loading() || view.get_sources_loading());
    click(1347., 647.);
    assert!(view.get_sources_loading());
    wait(&|| view.get_sources_loading());
    slint::platform::update_timers_and_animations();
    assert!(played.borrow().is_empty());
    assert_eq!(view.get_stream_choices().row_data(0).unwrap().note, "Stremio");
    click(800., 520.);

    // A changed catalogue must invalidate a positive page as well. Attach
    // the exact ID's stream and retain the original Wikidata identity.
    let other = dir.join("other.json");
    std::fs::write(&other, br#"[{"imdb_id":"tt0816692","title":"Other label","streams":[{"url":"https://example.org/film.mp4"}]}]"#).unwrap();
    prefs.invoke_save_catalogue(other.to_string_lossy().as_ref().into());
    wait(&|| prefs.get_checking_catalogue());
    title::show(13417189, false);
    wait(&|| view.get_loading() || view.get_sources_loading());
    assert_eq!(view.get_film().id, 13417189);
    assert_eq!(view.get_film().title, "Interstellar");
    assert_eq!(view.get_best(), "stream:0");
    assert_eq!(view.get_sources().row_data(1).unwrap().kind, "trailer");
    assert!(!view.get_has_p2p());
    assert!(view.get_stremio_key().is_empty());
    click(1227., 647.);
    wait(&|| view.get_sources_loading());
    slint::platform::update_timers_and_animations();
    assert_eq!(&*played.borrow(), "stream:stremio:0");
    assert_eq!(view.get_stream_choices().row_data(1).unwrap().key, "stream:0");
}

use super::*;
use std::fs;

pub(super) struct Temp(pub(super) PathBuf);
impl Temp {
    pub(super) fn new() -> Self {
        Self(std::env::temp_dir().join(format!("tubcal-{}", secret().unwrap())))
    }
    pub(super) fn open(&self) -> Backend {
        Backend::open(&self.0, Default::default(), false).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn legacy_database_preserved() {
    let tmp = Temp::new();
    let dir = &tmp.0;
    fs::create_dir(dir).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let file = dir.join("tubcal.db");
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("CREATE TABLE history(id INTEGER PRIMARY KEY,platform TEXT,item_id TEXT UNIQUE,title TEXT,source_id TEXT,source_name TEXT,thumbnail TEXT,url TEXT,watch_count INTEGER DEFAULT 1,watched_at INTEGER);
        INSERT INTO history(platform,item_id,title,watched_at) VALUES('youtube','yt:old','old title',1);
        CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        INSERT INTO settings VALUES('fast_mode','true'),('_oauth_state_anilist','\"sensitive\"');
        CREATE TABLE other(important INTEGER); INSERT INTO other VALUES(42);").unwrap();
    drop(db);
    let app = tmp.open();
    assert_eq!(
        app.get("/history?platform=youtube").unwrap()["items"][0]["title"],
        "old title"
    );
    let prefs = app.get("/settings").unwrap();
    assert!(prefs.b("fast_mode"));
    assert!(!prefs.to_string().contains("sensitive"));
    assert_eq!(
        app.db()
            .query_row("SELECT important FROM other", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        42
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
}
#[test]
fn desktop_only_and_atomic_settings() {
    let dir = Temp::new();
    let app = dir.open();
    for path in [
        "/health",
        "/editor",
        "/github",
        "/oauth/anilist/start",
        "/api/settings",
        "/anime/reviews",
        "/data/restore",
    ] {
        assert!(app.get(path).is_err(), "{path}");
    }
    assert!(
        app.put("/settings", &json!({"fast_mode":true,"unrecognized":true}))
            .is_err()
    );
    assert!(!app.get("/settings").unwrap().b("fast_mode"));
    assert!(app.put("/settings", &json!({"quiet_hours":[7,7]})).is_err());
    app.put(
        "/settings",
        &json!({"player_volume":0.2,"anime_sub_pref":"dub","quiet_hours":[23,7]}),
    )
    .unwrap();
    drop(app);
    assert_eq!(
        dir.open().get("/settings").unwrap()["anime_sub_pref"],
        "dub"
    );
}
#[test]
fn saved_id_escaping_notes_undo_and_links() {
    let dir = Temp::new();
    let app = dir.open();
    let iid = "article:a/b?# 短い%27'";
    let path = format!("/saved/{}", seg(iid));
    app.post("/saved",&json!({"item":{"id":iid,"platform":"news","url":"file:///bad","thumbnail":"//untrusted","title":"A","saved_at":100}})).unwrap();
    let item = app.patch(&path, &json!({"note":"  test  "})).unwrap();
    assert_eq!(item["note"], "test");
    assert!(item.get("url").is_none());
    assert!(item.get("thumbnail").is_none());
    let done = app.patch(&path, &json!({"done":true})).unwrap();
    assert!(done.i("done_at").is_some());
    assert!(app.delete(&path).unwrap().b("removed"));
    app.post("/saved", &json!({"item":done})).unwrap();
    assert_eq!(app.get("/saved").unwrap()["items"][0], done);
}
#[test]
fn private_mode_and_resume() {
    let dir = Temp::new();
    let app = dir.open();
    let item = json!({"item":{"id":"yt:demo","platform":"youtube","title":"sample"}});
    let progress = json!({"item_id":"yt:demo","position":10.0,"duration":20.0});
    app.set_private(true);
    assert_eq!(app.get("/youtube/discover").unwrap(), json!({"items":[]}));
    app.post("/progress", &progress).unwrap();
    app.post("/history", &item).unwrap();
    assert_eq!(app.get("/progress").unwrap()["progress"], json!({}));
    assert!(app.history(false).unwrap().is_empty());
    app.set_private(false);
    app.post("/progress", &progress).unwrap();
    app.post("/history", &item).unwrap();
    assert_eq!(
        app.get("/youtube/continue").unwrap()["items"][0]["title"],
        "sample"
    );
    app.post(
        "/progress",
        &json!({"item_id":"yt:demo","position":19,"duration":20}),
    )
    .unwrap();
    assert!(
        app.get("/youtube/continue")
            .unwrap()
            .list("items")
            .is_empty()
    );
    app.post(
        "/progress",
        &json!({"item_id":"anime:9:1","position":19,"duration":20}),
    )
    .unwrap();
    assert!(app.delete("/history").is_err());
    assert_eq!(
        app.delete("/history?item_id=yt%3Ademo").unwrap()["cleared"],
        1
    );
    assert_eq!(
        app.get("/progress").unwrap()["progress"]["anime:9:1"]["position"],
        19.0
    );
}
#[test]
fn subscriptions_round_trip() {
    let dir = Temp::new();
    let app = dir.open();
    let channel = json!({"channel_id":"UC1234567890123456789012","title":"Channel","thumbnail":"https://example.org/i"});
    let sub = app.subscribe(&channel).unwrap();
    assert!(app.subscribe(&channel).is_err());
    assert_eq!(
        app.get("/subscriptions").unwrap()["youtube"][0]["display_name"],
        "Channel"
    );
    app.delete(&format!("/subscriptions/{}", sub["id"]))
        .unwrap();
    assert!(app.channels().unwrap().is_empty());
}
#[test]
fn expired_token_is_never_returned_or_used() {
    let dir = Temp::new();
    let app = dir.open();
    app.put(
        "/oauth/anilist/credentials",
        &json!({"client_id":"55","client_secret":"private-value"}),
    )
    .unwrap();
    app.db()
        .execute("UPDATE oauth SET access_token='expired', expires_at=1", [])
        .unwrap();
    let status = app.get("/oauth/status").unwrap();
    assert_eq!(
        status,
        json!({"anilist":{"configured":true,"connected":false}})
    );
    for path in [
        "/anime/reading",
        "/anime/lists",
        "/anime/notifications",
        "/anime/settings",
    ] {
        assert!(app.get(path).unwrap_err().contains("not connected"));
    }
    assert!(
        app.post("/anime/list", &json!({"media_id":1,"progress":2}))
            .is_err()
    );
    app.delete("/oauth/anilist").unwrap();
    assert!(!app.get("/oauth/status").unwrap()["anilist"].b("configured"));
}
#[test]
fn unsafe_targets_never_start_helpers() {
    let dir = Temp::new();
    let app = dir.open();
    for path in [
        "/youtube/stream/--help",
        "/youtube/video/a%2Fb",
        "/youtube/channel/../about",
        "/youtube/playlist/-x%20a",
        "/anime/stream/!",
    ] {
        assert!(app.get(path).is_err());
    }
    assert!(
        app.resolve_channel("https://example.org/channel/unknown")
            .is_err()
    );
    assert!(app.bytes("/img?u=https%3A%2F%2F127.0.0.1%2F").is_err());
}

#[test]
#[ignore = "contacts AniList with a public, anonymous query"]
fn public_anilist() {
    let dir = Temp::new();
    let app = dir.open();
    let d = app.get("/anime/media/1").unwrap();
    assert_eq!(d["id"], 1);
    assert!(!d.s("title").is_empty());
}

#[test]
#[ignore = "reads public AniList relations and title discussions anonymously"]
fn public_anilist_title_tabs() {
    let dir = Temp::new();
    let app = dir.open();
    let linked = app.get("/anime/relations?ids=16498").unwrap();
    assert!(
        linked
            .list("relations")
            .iter()
            .any(|r| { r.s("relation") == "SEQUEL" && r["media"].s("type") == "ANIME" })
    );
    let threads = app
        .get("/anime/threads?media_id=16498&sort=replies&page=1")
        .unwrap();
    let first = &threads["items"][0];
    let id = first.i("id").unwrap();
    let reader = app.get(&format!("/anime/thread/{id}?page=1")).unwrap();
    assert_eq!(reader["thread"]["id"], id);
    assert!(!reader.list("comments").is_empty());
}

#[test]
#[ignore = "contacts AniList with anonymous social queries"]
fn public_social() {
    let dir = Temp::new();
    let app = dir.open();
    for path in [
        "/anime/activity?page=1&kind=talk",
        "/anime/threads?sort=active&page=1",
    ] {
        let first = app.get_page(path).unwrap();
        assert!(!first.list("items").is_empty());
        assert!(first["items"][0].i("id").is_some());
        assert_eq!(first, app.get_page(path).unwrap());
    }
}

#[test]
#[ignore = "contacts YouTube with an anonymous search"]
fn public_youtube() {
    let dir = Temp::new();
    let app = dir.open();
    let d = app.get("/youtube/search?q=rust+programming").unwrap();
    assert!(!d.list("items").is_empty());
}

#[test]
fn refresh_during_fetch_discards_old_result() {
    let cache = Cache::default();
    let result = cache.get("key".into(), 60, || {
        cache.clear();
        Ok(json!("old"))
    });
    assert!(result.is_err());
    assert_eq!(
        cache.get("key".into(), 60, || Ok(json!("new"))).unwrap(),
        "new"
    );
}

#[cfg(unix)]
#[test]
fn database_permissions_and_shared_folder() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new();
    drop(dir.open());
    let file = dir.0.join("tubcal.db");
    assert_eq!(
        dir.0.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let alias = dir.0.join("link");
    std::os::unix::fs::symlink(&file, &alias).unwrap();
    assert!(db::open(&alias).is_err());
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(db::open(&file).is_err());
}

#[cfg(unix)]
#[test]
fn retry_after_anonymous_refusal_fetches_again_and_caches_playable_results_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new();
    drop(dir.open());
    let helper = dir.0.join("yt-dlp");
    fs::write(&helper, r#"#!/bin/sh
set -eu
case " $* " in
    *" --no-cookies --no-cookies-from-browser --no-mark-watched "*) ;;
    *) exit 1 ;;
esac
calls="$0.calls"
echo lookup >> "$calls"
# macOS wc pads the count with spaces, which case would match literally.
case $(wc -l < "$calls" | tr -d '[:space:]') in
    1)
        echo "WARNING: Sign in to confirm you're not a bot. Sensitive diagnostic" >&2
        echo '{"title":"Still has details","formats":[]}' ;;
    2)
        echo '{"formats":[{"vcodec":"none","protocol":"mhtml","height":90}]}' ;;
    3)
        echo '{"formats":[{"format_id":"18","height":360,"vcodec":"avc1","acodec":"aac","protocol":"https","url":"https://example.org/video"}]}' ;;
    *) exit 1 ;;
esac
"#).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    let app = Backend::open(&dir.0, helper, true).unwrap();
    let path = "/youtube/stream/abcdefghijk";
    let denied = app.get(path).unwrap();
    assert_eq!(denied.s("title"), "Still has details");
    assert!(denied.s("stream_error").contains("sign-in"));
    assert!(!denied.to_string().contains("Sensitive diagnostic"));
    assert_eq!(
        fs::read_to_string(dir.0.join("yt-dlp.calls")).unwrap(),
        "lookup\n"
    );
    let unsupported = app.get(path).unwrap();
    assert!(unsupported.s("stream_error").contains("playable format"));
    let available = app.get(path).unwrap();
    assert_eq!(available.list("streams").len(), 1);
    assert!(available.s("stream_error").is_empty());
    assert_eq!(app.get(path).unwrap(), available);
    assert_eq!(app.get("/youtube/video/abcdefghijk").unwrap(), available);
}

#[cfg(unix)]
#[test]
fn player_receives_only_local_media_links() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new();
    drop(dir.open());
    let helper = dir.0.join("yt-dlp");
    fs::write(&helper, r#"#!/bin/sh
set -eu
[ "$1" = "--ignore-config" ]
for last in "$@"; do :; done
[ "$last" = "https://www.youtube.com/watch?v=abcdefghijk" ]
echo '{"title":"Test","duration":52,"formats":[
{"format_id":"a","vcodec":"none","acodec":"aac","protocol":"https","url":"https://example.org/audio"},
{"format_id":"v","height":1080,"vcodec":"avc1","acodec":"none","protocol":"https","url":"https://example.org/video"},
{"format_id":"m","height":720,"vcodec":"avc1","acodec":"aac","protocol":"https","url":"https://example.org/muxed"},
{"format_id":"bad","height":2160,"protocol":"https","url":"https://127.0.0.1/private"}
]}'
"#).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    let app = Backend::open(&dir.0, helper, true).unwrap();
    let d = app.get("/youtube/stream/abcdefghijk").unwrap();
    assert_eq!(d["duration"], 52);
    let streams = d.list("streams");
    assert_eq!(streams.len(), 2);
    assert!(
        streams
            .iter()
            .all(|v| v.s("url").starts_with("http://127.0.0.1:"))
    );
    assert_eq!(streams[0]["height"], 1080);
    assert!(streams[0].s("audio_url").starts_with("http://127.0.0.1:"));
    assert!(streams[1]["audio_url"].is_null());
    assert!(!d.to_string().contains("example.org"));
    assert_eq!(app.get("/youtube/video/abcdefghijk").unwrap(), d);
    let fresh = app.get("/youtube/stream/abcdefghijk?refresh=1").unwrap();
    assert_ne!(fresh["streams"][0]["url"], streams[0]["url"]);
    assert_ne!(fresh["streams"][0]["audio_url"], streams[0]["audio_url"]);
    assert_eq!(app.get("/youtube/stream/abcdefghijk").unwrap(), fresh);
    assert_eq!(app.get("/youtube/video/abcdefghijk").unwrap(), fresh);
}

#[test]
#[ignore = "queries AniList for public reading and anime search results"]
fn public_searches() {
    let dir = Temp::new();
    let app = dir.open();
    for path in [
        "/anime/reading/search?q=haikyu",
        "/anime/search?q=haikyu",
        "/anime/discover?kind=trending",
    ] {
        let data = app
            .get(path)
            .unwrap_or_else(|e| panic!("{path} failed: {e}"));
        let items = data.list("items");
        assert!(!items.is_empty(), "{path}");
        assert!(
            items
                .iter()
                .all(|i| !i.b("adult") && !i.s("title").is_empty())
        );
    }
}

#[test]
#[ignore = "needs TUBCAL_TEST_YTDLP and public YouTube media access"]
fn public_video() {
    use std::io::{BufRead, BufReader, Write};
    let Some(helper) = std::env::var_os("TUBCAL_TEST_YTDLP") else {
        return;
    };
    let dir = Temp::new();
    let app = Backend::open(&dir.0, helper.into(), true).unwrap();
    let data = app.get("/youtube/stream/aqz-KE-bpKQ").unwrap();
    let stream = data
        .list("streams")
        .iter()
        .find(|f| f.s("kind") == "mp4")
        .expect("Expected an HTTPS video stream");
    let url = url::Url::parse(stream.s("url")).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let addr = format!("127.0.0.1:{}", url.port().unwrap());
    let mut socket = std::net::TcpStream::connect(&addr).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    write!(
        socket,
        "GET {} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=0-4095\r\n\r\n",
        url.path()
    )
    .unwrap();
    let mut response = BufReader::new(socket);
    let mut line = String::new();
    response.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 206"), "Expected partial content");
}

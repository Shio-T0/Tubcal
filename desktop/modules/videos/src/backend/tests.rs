use super::*;
use std::fs;
pub(super) use tubcal_core::backend::testing::Temp;

pub(super) fn youtube(tmp: &Temp, ytdlp: PathBuf) -> YouTube {
    YouTube::add(&tmp.open(), ytdlp).unwrap()
}
fn private(tmp: &Temp, ytdlp: PathBuf) -> YouTube {
    YouTube::add(&Backend::open(&tmp.0, true).unwrap(), ytdlp).unwrap()
}

#[test]
fn private_mode_and_resume() {
    let dir = Temp::new();
    let app = youtube(&dir, PathBuf::new());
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
    let app = youtube(&dir, PathBuf::new());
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
fn unsafe_targets_never_start_helpers() {
    let dir = Temp::new();
    let app = youtube(&dir, PathBuf::new());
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
#[ignore = "contacts YouTube with an anonymous search"]
fn public_youtube() {
    let dir = Temp::new();
    let app = youtube(&dir, PathBuf::new());
    let d = app.get("/youtube/search?q=rust+programming").unwrap();
    assert!(!d.list("items").is_empty());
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
    let app = private(&dir, helper);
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
    let app = private(&dir, helper);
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
#[ignore = "needs TUBCAL_TEST_YTDLP and public YouTube media access"]
fn public_video() {
    use std::io::{BufRead, BufReader, Write};
    let Some(helper) = std::env::var_os("TUBCAL_TEST_YTDLP") else {
        return;
    };
    let dir = Temp::new();
    let app = private(&dir, helper.into());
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

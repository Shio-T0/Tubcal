//! Public video APIs only. A fallback receives a video ID, never a watch
//! URL, Firefox profile, account headers, or the original media links.
use super::*;
use url::Url;

const INVIDIOUS: &str = "https://yt.chocolatemoo53.com";
const PIPED: &str = "https://pipedapi.kavin.rocks";
const BUDGET: Duration = Duration::from_secs(5);
const INVIDIOUS_TIMEOUT: Duration = Duration::from_millis(3500);

pub(crate) struct Sources {
    custom: Option<Url>,
    fetch: fn(&str, Duration) -> Result<Value>,
}

#[derive(Clone, Copy)]
enum Service {
    Invidious,
    Piped,
}

impl YouTube {
    /// The desktop opts in at startup. Standalone backend users and private
    /// sessions never send video identifiers to another service by default.
    pub fn set_youtube_fallback(&self, enabled: bool, instance: &str) -> Result<(), String> {
        let instance = instance.trim();
        let custom = if instance.is_empty() {
            None
        } else {
            let url = net::validate(instance)
                .ok()
                .filter(|u| {
                    u.path() == "/"
                        && u.query().is_none()
                        && u.fragment().is_none()
                        && u.domain()
                            .is_some_and(|d| d.contains('.') && !d.ends_with(".local"))
                })
                .ok_or("Enter an HTTPS Invidious address without a path, account or query.")?;
            Some(url)
        };
        *self.s.fallback.lock().unwrap() = enabled.then(|| {
            Arc::new(Sources {
                custom,
                fetch: net::video_api,
            })
        });
        Ok(())
    }

    fn sources(&self) -> Option<Arc<Sources>> {
        if self.private() {
            return None;
        }
        self.s.fallback.lock().unwrap().clone()
    }

    pub(super) fn try_alternative(&self, id: &str, meta: &mut Value, relay: &media::Relay) -> bool {
        let Some(sources) = self.sources() else {
            return false;
        };
        let current = || self.sources().is_some_and(|s| Arc::ptr_eq(&s, &sources));
        let fetch = |url: &str, timeout| {
            ensure!(current(), "Video sources changed.");
            (sources.fetch)(url, timeout)
        };
        let result = if meta.b("can_try_piped") {
            sources.piped(
                id,
                meta.b("unrestricted"),
                BUDGET - INVIDIOUS_TIMEOUT,
                fetch,
            )
        } else {
            sources.find(id, meta.b("unrestricted"), fetch)
        };
        let Some((name, video)) = result else {
            return false;
        };
        if !current() {
            return false;
        }
        let Ok(streams) = Self::streams(relay, video.list("formats"), true) else {
            return false;
        };
        if streams.is_empty() {
            return false;
        }
        for field in ["title", "author", "channel_id", "duration"] {
            if meta[field].is_null() || meta[field] == "" {
                meta[field] = video[field].clone();
            }
        }
        meta["streams"] = Value::Array(streams);
        meta["stream_source"] = json!(name);
        meta["can_try_piped"] = json!(name == "Invidious" && sources.custom.is_none());
        meta.as_object_mut().unwrap().remove("stream_error");
        true
    }
}

impl Sources {
    fn find(
        &self,
        id: &str,
        unrestricted: bool,
        mut fetch: impl FnMut(&str, Duration) -> Result<Value>,
    ) -> Option<(&'static str, Value)> {
        if !video_id(id) {
            return None;
        }
        // A custom server replaces both defaults. Only disclose the ID to a
        // second host if the first service cannot provide playable tracks.
        let origin = self
            .custom
            .as_ref()
            .map_or(INVIDIOUS, |u| u.as_str().trim_end_matches('/'));
        let first = if self.custom.is_some() {
            BUDGET
        } else {
            INVIDIOUS_TIMEOUT
        };
        let start = Instant::now();
        let url = format!("{origin}/api/v1/videos/{id}?local=true");
        if let Ok(data) = fetch(&url, first) {
            // Explicit access restrictions are final, including those from
            // the first provider. Do not retry them on the second provider.
            if restricted(&data) {
                return None;
            }
            if let Some(video) = Service::Invidious.video(origin, id, &data) {
                return Some(("Invidious", video));
            }
        }
        let remaining = BUDGET.checked_sub(start.elapsed())?;
        self.piped(id, unrestricted, remaining, fetch)
    }

    fn piped(
        &self,
        id: &str,
        unrestricted: bool,
        timeout: Duration,
        mut fetch: impl FnMut(&str, Duration) -> Result<Value>,
    ) -> Option<(&'static str, Value)> {
        if self.custom.is_some() || !video_id(id) {
            return None;
        }
        let data = fetch(&format!("{PIPED}/streams/{id}"), timeout).ok()?;
        // Piped does not always return an age rating. In that case only
        // proceed when YouTube itself reported an unrestricted video.
        if !unrestricted && data.i("ageLimit") != Some(0) {
            return None;
        }
        Some(("Piped", Service::Piped.video(PIPED, id, &data)?))
    }
}

fn restricted(data: &Value) -> bool {
    let error = data.s("error").to_ascii_lowercase();
    [
        "age-restricted",
        "confirm your age",
        "private video",
        "members only",
        "membership",
        "restricted mode",
        "not available in your country",
    ]
    .iter()
    .any(|s| error.contains(s))
        || data.b("paid")
        || data.b("premium")
        || data.b("isUpcoming")
        || data.b("isPrivate")
        || data.b("ageRestricted")
        || data.i("ageLimit").is_some_and(|age| age > 0)
        || data["isListed"] == false
        || data["isFamilyFriendly"] == false
}

impl Service {
    fn video(self, origin: &str, id: &str, data: &Value) -> Option<Value> {
        if restricted(data)
            || data.get("error").is_some_and(|e| !e.is_null())
            || data.get("videoId").is_some_and(|v| v != id)
        {
            return None;
        }
        let base = Url::parse(origin).ok()?;
        let (author, channel, duration, groups) = match self {
            Self::Invidious => {
                if data.s("videoId") != id || !data.b("isFamilyFriendly") || !data.b("isListed") {
                    return None;
                }
                (
                    data.s("author"),
                    data.s("authorId"),
                    data.i("lengthSeconds"),
                    ["formatStreams", "adaptiveFormats"],
                )
            }
            Self::Piped => (
                data.s("uploader"),
                data.s("uploaderUrl").trim_start_matches("/channel/"),
                data.i("duration"),
                ["videoStreams", "audioStreams"],
            ),
        };
        let formats: Vec<_> = groups
            .into_iter()
            .flat_map(|group| {
                data.list(group).iter().take(128).filter_map({
                    let base = &base;
                    move |f| self.track(base, group, f)
                })
            })
            .collect();
        let audio = formats.iter().any(|f| f.s("vcodec") == "none");
        if !formats
            .iter()
            .any(|f| f.s("vcodec") != "none" && (audio || f.s("acodec") != "none"))
        {
            return None;
        }
        Some(json!({
            "title":data.s("title").chars().take(256).collect::<String>(),
            "author":author.chars().take(128).collect::<String>(),
            "channel_id":channel_id(channel).then_some(channel),
            "duration":duration.filter(|d| *d > 0), "formats":formats
        }))
    }

    fn track(self, base: &Url, group: &str, f: &Value) -> Option<Value> {
        if f.b("has_drm") || f.b("drm") || f.get("cipher").is_some() {
            return None;
        }
        let url = base.join(f.s("url")).ok()?;
        let url = net::validate(url.as_str()).ok()?;
        let host = url.domain()?;
        let proxy = matches!(self, Self::Piped)
            && host.starts_with("pipedproxy")
            && host.ends_with(".kavin.rocks");
        if url.path() != "/videoplayback"
            || !(Some(host) == base.domain() || host.ends_with(".googlevideo.com") || proxy)
        {
            return None;
        }
        let mime = match self {
            Self::Invidious => f.s("type"),
            Self::Piped => f.s("mimeType"),
        };
        let audio = mime.starts_with("audio/");
        if !audio && !mime.starts_with("video/") {
            return None;
        }
        let split = group == "adaptiveFormats" || f.b("videoOnly");
        let height = if audio {
            0
        } else {
            f.i("height")
                .or_else(|| {
                    ["qualityLabel", "resolution", "quality"]
                        .into_iter()
                        .find_map(|k| f.s(k).split_once('p')?.0.parse().ok())
                })
                .filter(|h| (1..=8640).contains(h))?
        };
        let bitrate = f
            .i("bitrate")
            .or_else(|| f.s("bitrate").parse().ok())
            .unwrap_or_default();
        Some(json!({
            "url":url.as_str(), "protocol":"https", "height":height,
            "format_id":format!("alternate-{height}"), "tbr":bitrate, "abr":bitrate,
            "ext":if mime.starts_with("audio/mp4") {"m4a"} else if mime.starts_with("video/mp4") {"mp4"} else {"webm"},
            "vcodec":if audio {"none"} else {"video"},
            "acodec":if audio || !split {"audio"} else {"none"}
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "abcdefghijk";
    const PATH: &str = "/youtube/stream/abcdefghijk";

    fn invidious() -> Value {
        json!({
            "videoId":ID, "title":"From Invidious", "lengthSeconds":120,
            "isListed":true, "isFamilyFriendly":true,
            "formatStreams":[{"type":"video/mp4; codecs=avc1", "resolution":"360p",
                "url":"/videoplayback?itag=18"}],
            "adaptiveFormats":[
                {"type":"audio/mp4","bitrate":"120000","url":"/videoplayback?itag=140"},
                {"type":"video/webm","qualityLabel":"1080p60","url":"/videoplayback?itag=248"}
            ]
        })
    }

    fn piped() -> Value {
        json!({
            "title":"From Piped", "uploader":"Channel", "duration":124,
            "videoStreams":[{"mimeType":"video/mp4","quality":"720p", "videoOnly":true,
                "url":"https://pipedproxy-bom.kavin.rocks/videoplayback?track=video"}],
            "audioStreams":[{"mimeType":"audio/mp4","bitrate":128000,
                "url":"https://pipedproxy-bom.kavin.rocks/videoplayback?track=audio"}]
        })
    }

    fn configure(app: &YouTube, fetch: fn(&str, Duration) -> Result<Value>) {
        *app.s.fallback.lock().unwrap() = Some(Arc::new(Sources {
            custom: None,
            fetch,
        }));
    }

    #[test]
    fn adaptive_only_video_retains_alternate_encodings_per_track() {
        let dir = super::super::tests::Temp::new();
        let app = super::super::tests::youtube(&dir, PathBuf::new());
        configure(&app, |_, _| {
            let mut video = invidious();
            video["formatStreams"] = json!([]);
            video["adaptiveFormats"] = json!([
                {"type":"audio/mp4","bitrate":"50149","url":"/videoplayback?itag=139"},
                {"type":"audio/mp4","bitrate":"130496","url":"/videoplayback?itag=140"},
                {"type":"audio/webm","bitrate":"133649","url":"/videoplayback?itag=251"},
                {"type":"video/webm","qualityLabel":"1080p","url":"/videoplayback?itag=248"},
                {"type":"video/mp4","qualityLabel":"1080p","bitrate":"4405403","url":"/videoplayback?itag=137"},
                {"type":"video/mp4","qualityLabel":"1080p","bitrate":"4230038","url":"/videoplayback?itag=399"},
                {"type":"video/mp4","qualityLabel":"720p","url":"/videoplayback?itag=136"}
            ]);
            Ok(video)
        });
        let mut data = json!({});
        let relay = app.media();
        assert!(app.try_alternative(ID, &mut data, relay));
        let streams = data.list("streams");
        assert_eq!(streams.len(), 2);
        let url = |itag| format!("{INVIDIOUS}/videoplayback?itag={itag}");
        assert_eq!(
            backup::urls_of(streams[0].s("url")),
            [url(137), url(399), url(248)]
        );
        assert_eq!(backup::urls_of(streams[1].s("url")), [url(136)]);
        assert_eq!(
            backup::urls_of(streams[0].s("audio_url")),
            [url(140), url(139), url(251)]
        );
        assert_eq!(streams[0]["audio_url"], streams[1]["audio_url"]);
        assert!(!data.to_string().contains(INVIDIOUS));
    }

    #[test]
    fn failed_invidious_start_can_advance_to_piped_once_for_a_checked_video() {
        let dir = super::super::tests::Temp::new();
        let app = super::super::tests::youtube(&dir, PathBuf::new());
        configure(&app, |url, limit| {
            if url == format!("{INVIDIOUS}/api/v1/videos/{ID}?local=true") {
                return Ok(invidious());
            }
            assert_eq!(url, format!("{PIPED}/streams/{ID}"));
            assert_eq!(limit, BUDGET - INVIDIOUS_TIMEOUT);
            Ok(piped())
        });
        let last = format!("{PATH}?fallback=piped");
        let checked = |unrestricted| {
            app.s
                .videos
                .get(format!("video/{ID}"), 300, || {
                    Ok(json!({"can_fallback":true,"unrestricted":unrestricted}))
                })
                .unwrap();
            let first = app.get(&format!("{PATH}?fallback=1")).unwrap();
            assert_eq!(first["stream_source"], "Invidious");
            assert!(first.b("can_try_piped"));
        };
        assert!(app.get(&last).is_err());
        checked(true);
        assert!(
            app.get("/youtube/stream/xxxxxxxxxxx?fallback=piped")
                .is_err()
        );
        let data = app.get(&last).unwrap();
        assert_eq!(data["stream_source"], "Piped");
        assert!(!data.b("can_try_piped"));
        assert!(app.get(&last).is_err());
        // Piped omitted its age rating and YouTube didn't confirm age 0.
        checked(false);
        assert!(app.get(&last).is_err());
        checked(true);
        app.set_private(true);
        assert!(app.get(&last).is_err());
        app.set_private(false);
        checked(true);
        app.set_youtube_fallback(true, "https://alt.example.org")
            .unwrap();
        assert!(app.get(&last).is_err());
    }

    #[test]
    fn second_provider_only_after_failure_and_within_budget() {
        let app = super::super::tests::Temp::new();
        let app = super::super::tests::youtube(&app, PathBuf::new());
        configure(&app, |url, limit| {
            if url == format!("{INVIDIOUS}/api/v1/videos/{ID}?local=true") {
                assert_eq!(limit, INVIDIOUS_TIMEOUT);
                bail!("Server unavailable");
            }
            assert_eq!(url, format!("{PIPED}/streams/{ID}"));
            assert!(limit <= BUDGET);
            Ok(piped())
        });
        let mut data =
            json!({"title":"YouTube title", "stream_error":"No stream", "unrestricted":true});
        assert!(app.try_alternative(ID, &mut data, app.media()));
        assert_eq!(data["title"], "YouTube title");
        assert!(data.get("stream_error").is_none());
        assert_eq!(data["stream_source"], "Piped");
        assert_eq!(data["streams"][0]["height"], 720);
        assert!(
            data["streams"][0]
                .s("audio_url")
                .starts_with("http://127.0.0.1:")
        );
        assert!(!data.to_string().contains("kavin.rocks"));
    }

    #[test]
    fn custom_server_and_privacy_boundaries() {
        let dir = super::super::tests::Temp::new();
        let app = super::super::tests::youtube(&dir, PathBuf::new());
        assert!(app.sources().is_none());
        for invalid in [
            "http://alt.example.org",
            "https://127.0.0.1",
            "https://user:pass@alt.example.org",
            "https://alt.example.org/videos",
            "https://alt.example.org/?token=test",
        ] {
            assert!(app.set_youtube_fallback(true, invalid).is_err());
        }
        app.set_youtube_fallback(true, "https://alt.example.org/")
            .unwrap();
        let mut calls = 0;
        let result = app.sources().unwrap().find(ID, true, |url, budget| {
            assert_eq!(
                url,
                "https://alt.example.org/api/v1/videos/abcdefghijk?local=true"
            );
            assert_eq!(budget, BUDGET);
            calls += 1;
            bail!("Unavailable")
        });
        assert!(result.is_none());
        assert_eq!(calls, 1);
        app.set_private(true);
        assert!(app.sources().is_none());
        app.set_private(false);
        app.set_youtube_fallback(false, "").unwrap();
        assert!(app.sources().is_none());
    }

    #[test]
    fn reject_restricted_mismatched_and_unsafe_tracks() {
        let dir = super::super::tests::Temp::new();
        let app = super::super::tests::youtube(&dir, PathBuf::new());
        app.set_youtube_fallback(true, "").unwrap();
        let sources = app.sources().unwrap();
        for key in [
            "isFamilyFriendly",
            "isListed",
            "isPrivate",
            "premium",
            "paid",
            "ageRestricted",
            "isUpcoming",
        ] {
            let mut denied = invidious();
            denied[key] = json!(!denied.b(key));
            assert!(
                sources
                    .find(ID, true, |url, _| {
                        assert!(url.starts_with(INVIDIOUS));
                        Ok(denied.clone())
                    })
                    .is_none()
            );
        }
        let mut video = invidious();
        assert!(
            Service::Invidious
                .video(INVIDIOUS, "xxxxxxxxxxx", &video)
                .is_none()
        );
        video["adaptiveFormats"] = json!([]);
        for link in [
            "http://yt.chocolatemoo53.com/videoplayback",
            "https://127.0.0.1/videoplayback",
            "https://evil.example.org/videoplayback",
            "/admin",
            "file:///etc/passwd",
        ] {
            video["formatStreams"][0]["url"] = json!(link);
            assert!(Service::Invidious.video(INVIDIOUS, ID, &video).is_none());
        }
        let mut tracks = piped();
        tracks["ageLimit"] = json!(18);
        assert!(Service::Piped.video(PIPED, ID, &tracks).is_none());
        tracks["ageLimit"] = json!(0);
        tracks["audioStreams"] = json!([]);
        assert!(Service::Piped.video(PIPED, ID, &tracks).is_none());
    }

    #[test]
    fn switching_to_private_during_lookup_discards_the_response() {
        static ACTIVE: Mutex<Option<YouTube>> = Mutex::new(None);
        let dir = super::super::tests::Temp::new();
        let app = super::super::tests::youtube(&dir, PathBuf::new());
        configure(&app, |_, _| {
            ACTIVE.lock().unwrap().take().unwrap().set_private(true);
            Ok(invidious())
        });
        *ACTIVE.lock().unwrap() = Some(app.clone());
        let mut data = json!({});
        assert!(!app.try_alternative(ID, &mut data, app.media()));
        assert!(app.private());
        assert_eq!(data, json!({}));
    }

    #[cfg(unix)]
    #[test]
    fn full_lookup_retries_public_playback_only_and_does_not_cache_failure() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = super::super::tests::Temp::new();
        let helper = dir.0.join("yt-dlp");
        let app = super::super::tests::youtube(&dir, helper.clone());
        fs::write(&helper, r#"#!/bin/sh
set -eu
case $(cat "$0.mode") in
    refused) echo "WARNING: Sign in to confirm you're not a bot" >&2; echo '{"title":"Original","formats":[]}' ;;
    expired) echo "Account cookies are no longer valid" >&2; exit 1 ;;
    restricted) echo "Sign in to confirm your age" >&2; echo '{"formats":[]}' ;;
    private) echo '{"availability":"private","formats":[]}' ;;
    unlisted) echo '{"availability":"unlisted","formats":[]}' ;;
    adult) echo '{"age_limit":18,"formats":[]}' ;;
    empty) echo '{"formats":[]}' ;;
    normal) echo '{"formats":[{"vcodec":"avc1","acodec":"aac","height":360,"url":"https://example.org/video","protocol":"https"}]}' ;;
esac
"#).unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let mode = |value| fs::write(dir.0.join("yt-dlp.mode"), value).unwrap();
        configure(&app, |_, _| panic!("Unexpected third-party request"));
        assert!(app.get(&format!("{PATH}?fallback=1")).is_err());
        for reason in ["restricted", "private", "unlisted", "adult"] {
            mode(reason);
            assert!(app.get(PATH).unwrap().list("streams").is_empty());
        }
        app.set_private(true);
        mode("empty");
        assert!(app.get(PATH).unwrap().list("streams").is_empty());
        app.set_private(false);
        mode("normal");
        assert_eq!(app.get(PATH).unwrap().list("streams").len(), 1);
        configure(&app, |url, _| {
            assert_eq!(url, format!("{INVIDIOUS}/api/v1/videos/{ID}?local=true"));
            Ok(invidious())
        });
        assert_eq!(
            app.get(&format!("{PATH}?fallback=1")).unwrap()["stream_source"],
            "Invidious"
        );
        for reason in ["refused", "expired", "empty"] {
            mode(reason);
            let data = app.get(PATH).unwrap();
            assert_eq!(data["stream_source"], "Invidious");
            assert_eq!(data.list("streams").len(), 2);
            assert_eq!(data["streams"][0]["height"], 1080);
            assert!(data["streams"][1]["audio_url"].is_null());
            assert!(!data.to_string().contains(INVIDIOUS));
        }
        configure(&app, |_, _| bail!("Private server diagnostics"));
        mode("refused");
        let result = app.get(PATH).unwrap();
        assert!(result.s("stream_error").contains("sign-in"));
        assert!(!result.to_string().contains("diagnostics"));
        mode("normal");
        assert_eq!(app.get(PATH).unwrap().list("streams").len(), 1);
    }
}

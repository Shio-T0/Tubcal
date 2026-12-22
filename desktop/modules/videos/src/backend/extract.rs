use super::*;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;

const SIGN_IN: &str =
    "YouTube is asking for sign-in. Try again later or sign in under Settings → Videos.";
const RECONNECT: &str =
    "YouTube couldn’t verify this session. Sign out and sign in again under Settings → Videos.";
const NO_FORMATS: &str = "YouTube didn't return a playable format. Try again later.";
const STOPPED: &str = "The stream stopped. Try again, or watch it on YouTube.";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lookup {
    Normal,
    Refresh,
    Backup,
    Piped,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Issue {
    message: &'static str,
    retryable: bool,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}
impl std::error::Error for Issue {}

fn public_video(video: &Value) -> bool {
    matches!(video.s("availability"), "" | "public")
        && video.i("age_limit").unwrap_or_default() == 0
        && !video.b("is_private")
        && !video.b("is_unlisted")
        && !video.b("has_drm")
        && !video.list("formats").iter().any(|f| f.b("has_drm"))
        && video.s("live_status") != "is_upcoming"
}

// yt-dlp can return successful metadata-only JSON and put the reason on
// stderr. Never forward its raw diagnostics, which may contain URLs or paths.
fn playback_issue(stderr: &[u8]) -> Option<Issue> {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let (message, retryable) = if text.contains("private video") {
        ("This video is private.", false)
    } else if [
        "age-restricted",
        "age restricted",
        "confirm your age",
        "verify your age",
        "members-only",
        "members only",
        "membership",
        "join this channel",
        "restricted mode",
        "not available in your country",
        "geo-restricted",
        "copyright",
        "removed",
        "deleted",
        "purchase",
        "rental",
        "premium only",
        "drm protected",
        "drm-protected",
        "premieres in",
        "will begin in",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        ("This video is restricted or unavailable on YouTube.", false)
    } else if text.contains("not a bot") || text.contains("account cookies are no longer valid") {
        (SIGN_IN, true)
    } else if text.contains("sign in to confirm")
        || text.contains("login_required")
        || text.contains("login details are needed")
    {
        (SIGN_IN, false)
    } else if text.contains("http error 429") || text.contains("rate-limited") {
        (
            "YouTube is temporarily limiting requests. Try again later.",
            false,
        )
    } else if text.contains("no video formats")
        || text.contains("requested format is not available")
    {
        (NO_FORMATS, true)
    } else if text.contains("no supported javascript runtime")
        || text.contains("challenge solving failed")
    {
        (
            "The YouTube player helper couldn't load this video. Check yt-dlp and Node.js.",
            true,
        )
    } else {
        return None;
    };
    Some(Issue { message, retryable })
}

#[test]
fn only_requests_for_the_same_video_share_extraction() {
    let dir = super::tests::Temp::new();
    let app = super::tests::youtube(&dir, PathBuf::new());
    let first = app.video_lock("abcdefghijk");
    let _guard = first.lock().unwrap();
    assert!(app.video_lock("abcdefghijk").try_lock().is_err());
    assert!(app.video_lock("12345678901").try_lock().is_ok());
}

impl YouTube {
    /// Spawn only a known helper with a backend-constructed YouTube URL.
    /// Browsing and comments always use the anonymous path.
    pub(super) fn extract(&self, target: &str, args: &[&str]) -> Result<Value> {
        self.run_extractor(target, args, false)
            .map(|(data, _)| data)
    }

    pub(super) fn run_extractor(
        &self,
        target: &str,
        args: &[&str],
        signed_in: bool,
    ) -> Result<(Value, Option<Issue>)> {
        const LIMIT: u64 = 24 * 1024 * 1024;
        let exe = &self.s.ytdlp;
        ensure!(exe.is_absolute(), "Install yt-dlp to play videos.");
        let node = exe.with_file_name(if cfg!(windows) { "node.exe" } else { "node" });
        let mut cmd = Command::new(exe);
        cmd.args(["--ignore-config", "--no-plugin-dirs", "--no-cookies"]);
        if signed_in {
            ensure!(!self.private(), "Sign-in is off in private mode.");
            let profile = self.s.login.session_profile()?;
            cmd.arg("--cookies-from-browser")
                .arg(format!("firefox:{}", profile.display()));
        } else {
            cmd.arg("--no-cookies-from-browser");
        }
        cmd.args([
            "--no-mark-watched",
            "--no-cache-dir",
            "--proxy",
            "",
            "--socket-timeout",
            "10",
            "--retries",
            "1",
            "--extractor-retries",
            "1",
            "--ignore-no-formats-error",
            "--no-js-runtimes",
            "--js-runtimes",
        ])
        .arg(if node.is_file() {
            format!("node:{}", node.display())
        } else {
            "node".to_string()
        })
        .args(["-J"])
        .args(args)
        .arg("--")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        for key in [
            "NODE_OPTIONS",
            "NODE_PATH",
            "PYTHONPATH",
            "PYTHONHOME",
            "YTDLP_CONFIG_LOCATION",
        ] {
            cmd.env_remove(key);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd
            .spawn()
            .map_err(|_| anyhow::anyhow!("Could not start yt-dlp."))?;
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let diagnostics = thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.by_ref().take(64 * 1024).read_to_end(&mut buf);
            let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            playback_issue(&buf)
        });
        let reader = thread::spawn(move || {
            let mut out = vec![];
            stdout.take(LIMIT + 1).read_to_end(&mut out)?;
            Ok::<_, std::io::Error>(out)
        });
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if start.elapsed() > Duration::from_secs(55) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("YouTube took too long to answer.");
            }
            thread::sleep(Duration::from_millis(40));
        };
        let mut issue = diagnostics.join().unwrap_or(None);
        if let Some(reason) = issue.as_mut()
            && reason.message == SIGN_IN
        {
            if signed_in {
                reason.message = RECONNECT;
            } else if self.private() {
                reason.message = "YouTube is asking for sign-in. Private mode keeps playback anonymous. Try again later.";
            }
        }
        if !status.success() {
            return Err(issue
                .unwrap_or(Issue {
                    message: "YouTube could not provide this item. Check for an updated yt-dlp.",
                    retryable: false,
                })
                .into());
        }
        let bytes = reader
            .join()
            .map_err(|_| anyhow::anyhow!("Could not read the video details."))??;
        ensure!(bytes.len() as u64 <= LIMIT, "Video response too large.");
        Ok((serde_json::from_slice(&bytes)?, issue))
    }
    // Serialize extraction and cache changes for this ID only.
    fn video_lock(&self, id: &str) -> Arc<Mutex<()>> {
        let mut locks = self.s.locks.lock().unwrap();
        if let Some(lock) = locks.get(id).and_then(|weak| weak.upgrade()) {
            return lock;
        }
        locks.retain(|_, weak| weak.strong_count() > 0);
        let lock = Arc::new(Mutex::new(()));
        locks.insert(id.to_owned(), Arc::downgrade(&lock));
        lock
    }

    pub(super) fn video(&self, id: &str, lookup: Lookup) -> Result<Value> {
        ensure!(video_id(id), "Invalid video ID.");
        let lock = self.video_lock(id);
        let _guard = lock.lock().unwrap();
        let session = self.youtube_session();
        let (cache, relay) = session
            .as_ref()
            .map_or((&self.s.videos, self.media()), |s| (&s.videos, &s.media));
        let fallback = matches!(lookup, Lookup::Backup | Lookup::Piped);
        // A failed Invidious startup may advance to Piped once. Keep only
        // eligibility in the same session cache, never the failed streams.
        let pending = format!("piped/{id}");
        let key = if lookup == Lookup::Piped {
            pending.clone()
        } else {
            cache.remove(&pending);
            format!("video/{id}")
        };
        if lookup == Lookup::Refresh {
            cache.remove(&key);
        }
        let mut data = cache.get(key.clone(), 300, || {
            // A final mpv startup failure can only use an already checked
            // video. Never turn a bare ID into a direct third-party request.
            ensure!(!fallback, STOPPED);
            let (video, issue) =
                match self.run_extractor(&watch(id), &["--no-playlist"], session.is_some()) {
                    Ok(result) => result,
                    Err(e) if e.downcast_ref::<Issue>().is_some_and(|i| i.retryable) => {
                        let mut meta = json!({});
                        if self.try_alternative(id, &mut meta, relay) {
                            return Ok(meta);
                        }
                        return Err(e);
                    }
                    Err(e) => return Err(e),
                };
            let mut meta = metadata(&video);
            let streams = Self::streams(relay, video.list("formats"), false)?;
            if streams.is_empty() {
                meta["stream_error"] = json!(issue.map_or(NO_FORMATS, |i| i.message));
            }
            meta["can_fallback"] = json!(public_video(&video) && issue.is_none_or(|i| i.retryable));
            meta["unrestricted"] = json!(video.i("age_limit") == Some(0));
            meta["streams"] = Value::Array(streams);
            Ok(meta)
        })?;
        // Metadata is useful for links and upcoming videos, but an empty
        // result must never satisfy the next click on Try again.
        if data.list("streams").is_empty() || fallback || !data.s("stream_source").is_empty() {
            cache.remove(&key);
            if data.b("can_fallback") || lookup == Lookup::Piped {
                self.try_alternative(id, &mut data, relay);
            }
            ensure!(!fallback || !data.s("stream_source").is_empty(), STOPPED);
            if data.b("can_try_piped") {
                cache.get(pending, 300, || {
                    Ok(json!({"unrestricted":data.b("unrestricted"), "can_try_piped":true}))
                })?;
            }
        }
        if let Some(session) = &session {
            ensure!(
                self.youtube_session()
                    .is_some_and(|s| Arc::ptr_eq(&s, session)),
                "The YouTube session changed. Try again."
            );
        }
        Ok(data)
    }

    /// Keep a single choice per height. A muxed format can play immediately.
    /// For higher resolutions mpv can pair separate HTTPS video and audio tracks.
    pub(super) fn streams(
        relay: &media::Relay,
        formats: &[Value],
        backup: bool,
    ) -> Result<Vec<Value>> {
        let mut audio: Vec<_> = formats
            .iter()
            .filter(|f| {
                f.s("vcodec") == "none"
                    && f.s("acodec") != "none"
                    && f.s("protocol") == "https"
                    && !f.b("has_drm")
                    && net::validate(f.s("url")).is_ok()
            })
            .collect();
        let rank = |f: &&Value| {
            (
                f.i("language_preference").unwrap_or(0),
                f.s("ext") == "m4a",
                f.i("abr"),
            )
        };
        let audio = if backup && !audio.is_empty() {
            audio.sort_by_key(|f| Reverse(rank(f)));
            Some(backup::track(relay, audio.iter().map(|f| f.s("url")))?)
        } else if let Some(best) = audio.into_iter().max_by_key(rank) {
            Some(relay.register(best.s("url"), "", false)?)
        } else {
            None
        };
        let mut sizes = std::collections::BTreeMap::new();
        for f in formats {
            let Some(height) = f.i("height").filter(|h| *h > 0) else {
                continue;
            };
            if f.b("has_drm")
                || f.s("vcodec") == "none"
                || !matches!(f.s("protocol"), "https" | "m3u8" | "m3u8_native")
                || net::validate(f.s("url")).is_err()
            {
                continue;
            }
            let hls = f.s("protocol").starts_with("m3u8");
            let split = f.s("acodec") == "none";
            if split && (audio.is_none() || hls) {
                continue;
            }
            let rank = (!split, !hls, f.s("ext") == "mp4", f.i("tbr"));
            sizes.entry(height).or_insert_with(Vec::new).push((rank, f));
        }
        let mut streams = vec![];
        for (height, mut choices) in sizes.into_iter().rev() {
            choices.sort_by_key(|(rank, _)| Reverse(*rank));
            let (_, f) = choices[0];
            let hls = f.s("protocol").starts_with("m3u8");
            let split = f.s("acodec") == "none";
            let url = if backup {
                // A video-only file and a muxed file require different mpv
                // audio settings, even when they have the same resolution.
                backup::track(relay, 
                    choices
                        .iter()
                        .filter(|(_, track)| (track.s("acodec") == "none") == split)
                        .map(|(_, track)| track.s("url")),
                )?
            } else {
                relay.register(f.s("url"), "", hls)?
            };
            let audio_url = if split { audio.as_deref() } else { None };
            streams.push(json!({
                "height": height, "quality": format!("{height}p"), "itag": f["format_id"],
                "kind": if hls { "hls" } else { "mp4" }, "url": url, "audio_url": audio_url
            }));
        }
        Ok(streams)
    }

    pub(super) fn flat(&self, url: &str, page: i64, count: i64, lists: bool) -> Result<Value> {
        let start = (page - 1) * count + 1;
        let info = self.extract(
            url,
            &[
                "--flat-playlist",
                "--playlist-items",
                &format!("{start}:{}", start + count),
            ],
        )?;
        let entries = info.list("entries");
        let author = info.s("channel");
        let items=entries.iter().take(count as usize).filter_map(|e|{
            let id=e.s("id");
            if lists{
                if !safe_id(id){return None}
                return Some(json!({"playlist_id":id,"title":e["title"],"author":author,"thumbnail":thumb(e),"video_count":e["playlist_count"]}))
            }
            if !video_id(id){return None}
            let owner=if e.s("channel").is_empty(){author}else{e.s("channel")};
            let cid=if e.s("channel_id").is_empty(){info.s("channel_id")}else{e.s("channel_id")};
            let mut v=item(id,e.s("title"),owner,cid);
            v["published_at"]=e["timestamp"].clone();
            let x=&mut v["extra"];
            x["description"]=e["description"].clone();
            x["view_count"]=e["view_count"].clone();
            x["length_seconds"]=e["duration"].clone();
            x["scheduled_at"]=e["release_timestamp"].clone();
            if matches!(e.s("live_status"),"is_live"|"is_upcoming"){x["live_status"]=e["live_status"].clone();}
            Some(v)
        }).collect::<Vec<_>>();
        let next = (entries.len() > count as usize).then(|| format!("flat-{}", page + 1));
        Ok(
            json!({"items":items,"title":info["title"],"author":author,"video_count":info["playlist_count"],"continuation":next}),
        )
    }
    pub(super) fn comments(&self, id: &str, q: &Query, replies: bool) -> Result<Value> {
        ensure!(video_id(id), "Invalid video ID.");
        let sort = if q.arg("sort") == "new" { "new" } else { "top" };
        let parent = q.arg("token");
        let (sort, parent) = if replies {
            parent
                .split_once(':')
                .ok_or_else(|| anyhow::anyhow!("Missing reply ID."))?
        } else {
            (sort, "")
        };
        ensure!(matches!(sort, "new" | "top"), "Invalid comment order.");
        let data = self
            .s
            .videos
            .get(format!("comments/{id}/{sort}"), 600, || {
                let mut d = self.extract(
                    &watch(id),
                    &[
                        "--no-playlist",
                        "--write-comments",
                        "--extractor-args",
                        &format!("youtube:comment_sort={sort};max_comments=200,100,100,20,1"),
                    ],
                )?;
                Ok(json!({"comments":d["comments"].take(),"count":d["comment_count"]}))
            })?;
        let offset = q.arg("continuation").parse::<usize>().unwrap_or(0).min(200);
        let all = data.list("comments");
        let rows = all
            .iter()
            .filter(|c| {
                if replies {
                    c.s("parent") == parent
                } else {
                    matches!(c.s("parent"), "" | "root")
                }
            })
            .skip(offset)
            .take(31)
            .collect::<Vec<_>>();
        let next = (rows.len() > 30).then(|| (offset + 30).to_string());
        let comments=rows.iter().take(30).map(|c|{
            let cid=c.s("id");
            let count=all.iter().filter(|r|r.s("parent")==cid).count();
            json!({"id":cid,"author":c["author"],"author_id":c["author_id"],"author_thumb":c["author_thumbnail"],"created_at":c["timestamp"],
             "score":c["like_count"],"reply_count":count,"reply_token":format!("{sort}:{cid}"),"is_owner":c["author_is_uploader"],"is_pinned":c["is_pinned"],
             "hearted":c["is_favorited"],"body_html":html_escape::encode_text(c.s("text")).replace('\n',"<br>")})
        }).collect::<Vec<_>>();
        Ok(
            json!({"comments":comments,"continuation":next,"count":data["count"],"disabled":all.is_empty()}),
        )
    }
}
pub(super) fn thumb(v: &Value) -> &str {
    v.list("thumbnails")
        .iter()
        .rev()
        .find_map(|t| t["url"].as_str())
        .unwrap_or_else(|| v.s("thumbnail"))
}
fn metadata(d: &Value) -> Value {
    let mut m = json!({"author":d["channel"],"channel_followers":d["channel_follower_count"],"published_at":d["timestamp"],"scheduled_at":d["release_timestamp"],
        "chapters":d.list("chapters").iter().map(|c|json!({"start":c["start_time"],"end":c["end_time"],"title":c["title"]})).collect::<Vec<_>>(),
        "heatmap":d.list("heatmap").iter().map(|p|&p["value"]).collect::<Vec<_>>()});
    for k in [
        "title",
        "channel_id",
        "duration",
        "description",
        "tags",
        "thumbnail",
        "live_status",
        "view_count",
        "like_count",
        "comment_count",
    ] {
        m[k] = d[k].clone();
    }
    m
}

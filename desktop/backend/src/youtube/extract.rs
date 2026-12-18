use super::*;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;

#[test]
fn only_requests_for_the_same_video_share_extraction() {
    let dir = crate::tests::Temp::new();
    let app = dir.open();
    let first = app.video_lock("abcdefghijk");
    let _guard = first.lock().unwrap();
    assert!(app.video_lock("abcdefghijk").try_lock().is_err());
    assert!(app.video_lock("12345678901").try_lock().is_ok());
}

impl Backend {
    /// Spawn only a known helper with a backend-constructed YouTube URL.
    /// No shell, playlist expansion on single items, user plugins, cookie
    /// jars, inherited proxy settings or unbounded command output.
    pub(super) fn extract(&self, target: &str, args: &[&str]) -> Result<Value> {
        const LIMIT: u64 = 24 * 1024 * 1024;
        let exe = &self.0.ytdlp;
        ensure!(exe.is_absolute(), "Install yt-dlp to play videos.");
        let node = exe.with_file_name(if cfg!(windows) { "node.exe" } else { "node" });
        let mut cmd = Command::new(exe);
        cmd.args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-cache-dir",
            "--proxy",
            "",
            "--socket-timeout",
            "10",
            "--retries",
            "1",
            "--extractor-retries",
            "1",
            "--no-warnings",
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
        .stderr(Stdio::null());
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
        let reader = thread::spawn(move || {
            let mut out = vec![];
            stdout.take(LIMIT + 1).read_to_end(&mut out)?;
            Ok::<_, std::io::Error>(out)
        });
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(
                    status.success(),
                    "YouTube could not provide this item. Check for an updated yt-dlp."
                );
                break;
            }
            if start.elapsed() > Duration::from_secs(55) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("YouTube took too long to answer.");
            }
            thread::sleep(Duration::from_millis(40));
        }
        let bytes = reader
            .join()
            .map_err(|_| anyhow::anyhow!("Could not read the video details."))??;
        ensure!(bytes.len() as u64 <= LIMIT, "Video response too large.");
        Ok(serde_json::from_slice(&bytes)?)
    }
    // The UI requests streams and metadata for the same video together.
    // Share that extraction without blocking requests for other videos.
    fn video_lock(&self, id: &str) -> Arc<Mutex<()>> {
        let mut locks = self.0.video_locks.lock().unwrap();
        if let Some(lock) = locks.get(id).and_then(|weak| weak.upgrade()) {
            return lock;
        }
        locks.retain(|_, weak| weak.strong_count() > 0);
        let lock = Arc::new(Mutex::new(()));
        locks.insert(id.to_owned(), Arc::downgrade(&lock));
        lock
    }

    pub(super) fn video(&self, id: &str) -> Result<Value> {
        ensure!(video_id(id), "Invalid video ID.");
        let lock = self.video_lock(id);
        let _guard = lock.lock().unwrap();
        self.0.videos.get(format!("video/{id}"), 300, || {
            let video = self.extract(&watch(id), &["--no-playlist"])?;
            let mut meta = metadata(&video);
            meta["streams"] = Value::Array(self.streams(video.list("formats"))?);
            Ok(meta)
        })
    }

    /// Keep a single choice per height. A muxed format can play immediately.
    /// For higher resolutions mpv can pair separate HTTPS video and audio tracks.
    fn streams(&self, formats: &[Value]) -> Result<Vec<Value>> {
        let audio = formats
            .iter()
            .filter(|f| {
                f.s("vcodec") == "none"
                    && f.s("acodec") != "none"
                    && f.s("protocol") == "https"
                    && !f.b("has_drm")
                    && net::validate(f.s("url")).is_ok()
            })
            .max_by_key(|f| {
                (
                    f.i("language_preference").unwrap_or(0),
                    f.s("ext") == "m4a",
                    f.i("abr"),
                )
            });
        let audio = audio
            .map(|f| self.0.media.register(f.s("url"), "", false))
            .transpose()?;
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
            if sizes.get(&height).is_none_or(|(old, _)| rank > *old) {
                sizes.insert(height, (rank, f));
            }
        }
        let mut streams = vec![];
        for (height, (_, f)) in sizes.into_iter().rev() {
            let hls = f.s("protocol").starts_with("m3u8");
            let url = self.0.media.register(f.s("url"), "", hls)?;
            let audio_url = if f.s("acodec") == "none" {
                audio.as_deref()
            } else {
                None
            };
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
            .0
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

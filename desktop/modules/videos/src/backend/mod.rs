//! Only the login check and video resolution use the optional YouTube
//! session. All other reads are anonymous.
use rusqlite::params;
pub use tubcal_core::backend::kit::*;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::thread;
mod backup;
mod extract;
mod fallback;
mod innertube;
mod login;
use fallback::Sources;
use login::Login;

/// YouTube, as the room asks for it: the backend with what's kept between requests.
#[derive(Clone)]
pub struct YouTube {
    app: Backend,
    s: Arc<State>,
}
pub struct State {
    videos: Cache,
    login: Login,
    fallback: Mutex<Option<Arc<Sources>>>,
    ytdlp: PathBuf,
    locks: Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>,
}
impl std::ops::Deref for YouTube {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        &self.app
    }
}
impl YouTube {
    /// Join `app`, with yt-dlp at `ytdlp` (empty: none on this computer).
    pub fn add(app: &Backend, ytdlp: PathBuf) -> Result<Self, String> {
        let dir = app.file().parent().unwrap_or(Path::new("."));
        let s = Arc::new(State {
            videos: Cache::default(),
            login: Login::open(dir),
            fallback: Mutex::default(),
            ytdlp,
            locks: Mutex::default(),
        });
        app.add(include_str!("schema.sql"), Arc::new(Answers(s.clone())))?;
        Ok(Self {
            app: app.clone(),
            s,
        })
    }
}
struct Answers(Arc<State>);
impl Service for Answers {
    fn answer(
        &self,
        app: &Backend,
        method: &str,
        parts: &[&str],
        q: &Query,
        b: &Value,
    ) -> Option<Result<Value>> {
        let yt = YouTube {
            app: app.clone(),
            s: self.0.clone(),
        };
        Some(match (method, parts) {
            ("GET", ["youtube", "continue"]) => yt.resume(),
            ("GET", ["youtube", rest @ ..]) => yt.youtube(rest, q),
            ("GET", ["feed", "youtube"]) => yt.feed(false),
            (_, ["subscriptions", ..]) => yt.following(method, &parts[1..], b),
            ("GET" | "DELETE", ["history"]) => yt.watch_history(method, q),
            _ => return None,
        })
    }
    fn forget(&self, scope: &str) {
        if scope == "youtube" {
            self.0.clear();
        }
    }
    fn counts(&self, app: &Backend, into: &mut serde_json::Map<String, Value>) {
        let n = app.db().query_row(
            "SELECT count(*) FROM subscriptions WHERE platform='youtube'",
            [],
            |r| r.get::<_, i64>(0),
        );
        if let Ok(n) = n {
            into.insert("subscriptions".into(), n.into());
        }
    }
}

const YT: &str = "https://www.youtube.com";
fn safe_id(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn video_id(s: &str) -> bool {
    s.len() == 11 && safe_id(s)
}
fn channel_id(s: &str) -> bool {
    s.len() == 24 && s.starts_with("UC") && safe_id(s)
}
fn watch(id: &str) -> String {
    format!("{YT}/watch?v={id}")
}
fn item(id: &str, title: &str, author: &str, cid: &str) -> Value {
    json!({"id":format!("yt:{id}"),"platform":"youtube","title":title,"source":author,"author":author,"url":watch(id),
        "thumbnail":format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),"extra":{"video_id":id,"channel_id":cid}})
}
fn rss(cid: &str) -> Result<Value> {
    ensure!(channel_id(cid), "Invalid channel ID.");
    let xml = net::bytes(
        &format!("{YT}/feeds/videos.xml?channel_id={cid}"),
        "",
        2 * 1024 * 1024,
    )?;
    let feed = feed_rs::parser::parse(xml.as_slice())?;
    let name = feed.title.map(|t| t.content).unwrap_or_default();
    let items = feed
        .entries
        .into_iter()
        .filter_map(|e| {
            let id = e.id.strip_prefix("yt:video:")?;
            if !video_id(id) {
                return None;
            }
            let mut row = item(id, &e.title?.content, &name, cid);
            row["published_at"] = json!(e.published.map(|d| d.timestamp()));
            if let Some(desc) = e
                .media
                .first()
                .and_then(|m| m.description.as_ref())
                .or(e.summary.as_ref())
            {
                row["extra"]["description"] =
                    json!(desc.content.chars().take(400).collect::<String>());
            }
            Some(row)
        })
        .collect();
    Ok(Value::Array(items))
}
impl YouTube {
    fn channels(&self) -> Result<Vec<Value>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, source_id, display_name, thumbnail, added_at
             FROM subscriptions WHERE platform='youtube'
             ORDER BY display_name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "platform": "youtube",
                "id": r.get::<_, i64>(0)?,
                "source_id": r.get::<_, String>(1)?,
                "display_name": r.get::<_, String>(2)?,
                "thumbnail": r.get::<_, Option<String>>(3)?,
                "added_at": r.get::<_, i64>(4)?
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn subscribe(&self, c: &Value) -> Result<Value> {
        let db = self.db();
        let n = db.execute(
            "INSERT INTO subscriptions(platform,source_id,display_name,thumbnail,added_at)
             VALUES('youtube',?,?,?,unixepoch()) ON CONFLICT(platform,source_id) DO NOTHING",
            params![c.s("channel_id"), c.s("title"), c.s("thumbnail")],
        )?;
        ensure!(n == 1, "Already subscribed.");
        self.s.videos.clear();
        Ok(json!({
            "id": db.last_insert_rowid(), "platform": "youtube", "source_id": c["channel_id"],
            "display_name": c["title"], "thumbnail": c["thumbnail"]
        }))
    }

    fn history(&self, unfinished: bool) -> Result<Vec<Value>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT item_id, title, source_id, source_name, thumbnail, url,
                    position, duration, watched_at, watch_count
             FROM history WHERE platform='youtube'
               AND (?1=0 OR (position>5 AND position < duration*0.95))
             ORDER BY watched_at DESC, id DESC LIMIT ?2",
        )?;
        let limit = if unfinished { 30 } else { 200 };
        let rows = stmt.query_map(params![unfinished, limit], |r| {
            let text = |i| r.get::<_, Option<String>>(i);
            Ok(json!({
                "item_id": text(0)?, "title": text(1)?, "source_id": text(2)?,
                "source_name": text(3)?, "thumbnail": text(4)?, "url": text(5)?,
                "position": r.get::<_, f64>(6)?, "duration": r.get::<_, f64>(7)?,
                "watched_at": r.get::<_, i64>(8)?, "watch_count": r.get::<_, i64>(9)?
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn resume(&self) -> Result<Value> {
        let rows = self.history(true)?;
        let items = rows.iter().map(|r| {
            json!({
                "id": r["item_id"], "title": r["title"], "url": r["url"],
                "thumbnail": r["thumbnail"], "platform": "youtube",
                "source": r["source_name"], "published_at": r["watched_at"],
                "extra": {
                    "channel_id": r["source_id"], "video_id": r.s("item_id").trim_start_matches("yt:"),
                    "length_seconds": r["duration"], "position": r["position"]
                }
            })
        }).collect::<Vec<_>>();
        Ok(json!({"items":items}))
    }

    fn following(&self, method: &str, p: &[&str], b: &Value) -> Result<Value> {
        match (method, p) {
            ("GET", []) => Ok(json!({"youtube":self.channels()?})),
            ("POST", []) => {
                ensure!(b.s("platform") == "youtube", "Expected a YouTube channel.");
                let channel = self.resolve_channel(b.s("input").trim())?;
                self.subscribe(&channel)
            }
            ("DELETE", [sid]) => {
                ensure!(
                    self.db().execute(
                        "DELETE FROM subscriptions WHERE platform='youtube' AND id=?",
                        [id(sid)?]
                    )? == 1,
                    "Unknown channel."
                );
                self.s.videos.clear();
                Ok(json!({"deleted":true}))
            }
            _ => bail!("Unknown channel request."),
        }
    }

    fn watch_history(&self, method: &str, q: &Query) -> Result<Value> {
        if method == "GET" {
            return Ok(json!({"items":self.history(false)?}));
        }
        let item = q.arg("item_id");
        ensure!(
            !item.is_empty() || q.arg("platform") == "youtube",
            "Choose a history item or platform."
        );
        let n = self.db().execute(
            "DELETE FROM history WHERE platform='youtube' AND (?1='' OR item_id=?1)",
            [item],
        )?;
        self.s.videos.clear();
        Ok(json!({"cleared":n}))
    }

    fn resolve_channel(&self, input: &str) -> Result<Value> {
        ensure!(
            !input.is_empty() && input.len() < 1024,
            "Enter a channel ID, handle or name."
        );
        let path = if channel_id(input) {
            format!("channel/{input}")
        } else if let Some(handle) = input.strip_prefix('@') {
            format!("@{}", seg(handle))
        } else if input.contains("://") {
            let u = url::Url::parse(input)?;
            ensure!(
                matches!(
                    u.host_str(),
                    Some("www.youtube.com" | "m.youtube.com" | "youtube.com")
                ) && matches!(u.scheme(), "http" | "https"),
                "Expected a YouTube channel."
            );
            let parts = u.path().trim_matches('/').split('/').collect::<Vec<_>>();
            match parts.as_slice() {
                [s, ..] if s.starts_with('@') => s.to_string(),
                [k, n, ..] if matches!(*k, "user" | "c" | "channel") && !n.is_empty() => {
                    format!("{k}/{n}")
                }
                _ => bail!("Expected a channel link."),
            }
        } else {
            format!("channel/{}", innertube::find_channel(input)?)
        };
        let d = self.extract(
            &format!("{YT}/{path}"),
            &["--flat-playlist", "--playlist-end", "1"],
        )?;
        let cid = if channel_id(d.s("channel_id")) {
            d.s("channel_id")
        } else {
            d.s("id")
        };
        ensure!(channel_id(cid), "Channel unavailable.");
        let thumb = d
            .list("thumbnails")
            .iter()
            .rev()
            .find(|t| t.s("id").contains("avatar") || t.s("url").contains("=s"))
            .map(|t| t.s("url"))
            .unwrap_or_else(|| extract::thumb(&d));
        Ok(
            json!({"channel_id":cid,"title":d["channel"].as_str().unwrap_or_else(||d.s("title")),"thumbnail":thumb}),
        )
    }
    fn feed(&self, live: bool) -> Result<Value> {
        let channels = self.channels()?;
        let mut items = vec![];
        // Split the work over a bounded number of workers, independent of
        // subscription count. Failure of one channel doesn't hide the others.
        thread::scope(|scope| {
            let workers = channels.len().min(if live { 2 } else { 6 });
            let jobs = (0..workers)
                .map(|i| {
                    let channels = &channels;
                    scope.spawn(move || {
                        let mut rows = vec![];
                        for c in channels.iter().skip(i).step_by(workers) {
                            let cid = c.s("source_id");
                            if !channel_id(cid) {
                                continue;
                            }
                            let data = self.s.videos.get(
                                format!("feed/{live}/{cid}"),
                                if live { 80 } else { 600 },
                                || {
                                    if !live {
                                        return rss(cid);
                                    }
                                    let r = innertube::channel(cid, "streams", "")?;
                                    Ok(Value::Array(
                                        r.list("items")
                                            .iter()
                                            .filter(|v| {
                                                matches!(
                                                    v["extra"].s("live_status"),
                                                    "is_live" | "is_upcoming"
                                                )
                                            })
                                            .cloned()
                                            .collect(),
                                    ))
                                },
                            );
                            if let Ok(Value::Array(v)) = data {
                                for mut row in v {
                                    if row.s("source").is_empty() {
                                        row["source"] = c["display_name"].clone();
                                    }
                                    rows.push(row);
                                }
                            }
                        }
                        rows
                    })
                })
                .collect::<Vec<_>>();
            for j in jobs {
                items.extend(j.join().unwrap_or_default());
            }
        });
        items.sort_by_key(|v| Reverse(v.i("published_at")));
        items.truncate(120);
        Ok(json!({"items":items}))
    }
    fn discover(&self) -> Result<Value> {
        let history = self.history(false)?;
        let mut known = history
            .iter()
            .map(|r| r.s("item_id").to_string())
            .collect::<HashSet<_>>();
        let mut seeds = history
            .iter()
            .filter_map(|h| h.s("item_id").strip_prefix("yt:"))
            .filter(|v| video_id(v))
            .take(3)
            .map(str::to_string)
            .collect::<Vec<_>>();
        if seeds.is_empty() {
            seeds.extend(
                self.feed(false)?
                    .list("items")
                    .iter()
                    .take(2)
                    .map(|x| x["extra"].s("video_id").to_string()),
            );
        }
        let mut items = vec![];
        for vid in seeds {
            if self.private() {
                break;
            }
            if let Ok(d) = innertube::related(&vid, "") {
                items.extend(
                    d.list("items")
                        .iter()
                        .filter(|i| known.insert(i.s("id").to_string()))
                        .take(14)
                        .cloned(),
                );
            }
        }
        if items.is_empty() {
            return self.youtube(&["trending"], &Query::new());
        }
        Ok(json!({"items":items}))
    }
    fn youtube(&self, p: &[&str], q: &Query) -> Result<Value> {
        let next = q.arg("continuation");
        match p {
            ["video", id] => self.video(id, extract::Lookup::Normal),
            ["stream", id] => {
                let lookup = match (q.arg("refresh"), q.arg("fallback")) {
                    ("1", "1" | "piped") => bail!("Invalid playback request."),
                    ("1", _) => extract::Lookup::Refresh,
                    (_, "1") => extract::Lookup::Backup,
                    (_, "piped") => extract::Lookup::Piped,
                    _ => extract::Lookup::Normal,
                };
                self.video(id, lookup)
            }
            ["search"] => innertube::search(q.arg("q"), q.page(), next),
            ["find"] => innertube::find(q.arg("q"), q.arg("kind")),
            ["related", id] => innertube::related(id, next),
            ["comments", id] => self.comments(id, q, false),
            ["comments", id, "replies"] => self.comments(id, q, true),
            ["playlist", pid] if safe_id(pid) => {
                self.flat(&format!("{YT}/playlist?list={pid}"), 1, 500, false)
            }
            ["channel", cid, tab] if channel_id(cid) => {
                let url = format!("{YT}/channel/{cid}");
                match *tab {
                    "about" => self
                        .s
                        .videos
                        .get(format!("about/{cid}"), 3600, || self.resolve_channel(cid)),
                    // the last fifteen, with the day and the hour of each
                    "newest" => self
                        .s
                        .videos
                        .get(format!("newest/{cid}"), 300, || rss(cid)),
                    "videos" if next.starts_with("flat-") => {
                        let page = next[5..].parse::<i64>()?;
                        ensure!((2..=10000).contains(&page), "Invalid page.");
                        self.flat(&format!("{url}/videos"), page, 40, false)
                    }
                    "videos" => innertube::channel(cid, q.arg("sort"), next).or_else(|e| {
                        if !next.is_empty() {
                            return Err(e);
                        }
                        self.flat(&format!("{url}/videos"), 1, 40, false)
                    }),
                    "search" => self.flat(
                        &format!("{url}/search?query={}", seg(q.arg("q"))),
                        1,
                        60,
                        false,
                    ),
                    "playlists" => self.flat(&format!("{url}/playlists"), 1, 100, true),
                    _ => bail!("Unknown channel tab."),
                }
            }
            ["trending"] => self
                .s
                .videos
                .get("trending".into(), 900, innertube::trending),
            ["live"] => self.feed(true),
            ["discover"] if self.private() => Ok(json!({"items":[]})),
            ["discover"] => self
                .s
                .videos
                .get("discover".into(), 600, || self.discover()),
            _ => bail!("Unknown video request."),
        }
    }
    #[cfg(target_os = "linux")]
    pub fn start_notifications(&self) {
        use chrono::Timelike;
        let (weak, s) = (self.app.downgrade(), self.s.clone());
        thread::spawn(move || {
            let mut shown = HashSet::new();
            loop {
                thread::sleep(Duration::from_secs(90));
                let Some(app) = weak.upgrade() else { break };
                let app = YouTube { app, s: s.clone() };
                let Ok(prefs) = app.get("/settings") else {
                    continue;
                };
                if !prefs.b("notify_live") || app.private() {
                    continue;
                }
                let hour = i64::from(chrono::Local::now().hour());
                if let [a, b] = prefs.list("quiet_hours")
                    && let (Some(a), Some(b)) = (a.as_i64(), b.as_i64())
                    && (if a < b {
                        (a..b).contains(&hour)
                    } else {
                        hour >= a || hour < b
                    })
                {
                    continue;
                }
                let Ok(d) = app.feed(true) else { continue };
                shown.retain(|id| d.list("items").iter().any(|r| r.s("id") == id));
                for r in d.list("items") {
                    let Some(t) = r["extra"].i("scheduled_at") else {
                        continue;
                    };
                    if (1..=600).contains(&t.saturating_sub(now()))
                        && shown.insert(r.s("id").to_owned())
                    {
                        let body = format!("{} goes live soon\n{}", r.s("source"), r.s("title"));
                        let _ = std::process::Command::new("notify-send")
                            .args([
                                "-a",
                                "Tubcal",
                                "--",
                                "Tubcal",
                                &html_escape::encode_text(&body),
                            ])
                            .status();
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests;

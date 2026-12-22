//! Only the login check and video resolution use the optional YouTube
//! session. All other reads are anonymous.
use super::*;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::thread;
mod extract;
mod fallback;
mod innertube;
mod login;
pub(super) use fallback::Sources;
pub(super) use login::Login;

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
impl Backend {
    pub(super) fn resolve_channel(&self, input: &str) -> Result<Value> {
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
    pub(super) fn feed(&self, live: bool) -> Result<Value> {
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
                            let data = self.0.videos.get(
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
    pub(super) fn youtube(&self, p: &[&str], q: &Query) -> Result<Value> {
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
                        .0
                        .videos
                        .get(format!("about/{cid}"), 3600, || self.resolve_channel(cid)),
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
                .0
                .videos
                .get("trending".into(), 900, innertube::trending),
            ["live"] => self.feed(true),
            ["discover"] if self.private() => Ok(json!({"items":[]})),
            ["discover"] => self
                .0
                .videos
                .get("discover".into(), 600, || self.discover()),
            _ => bail!("Unknown video request."),
        }
    }
    #[cfg(target_os = "linux")]
    pub fn start_notifications(&self) {
        use chrono::Timelike;
        let weak = Arc::downgrade(&self.0);
        thread::spawn(move || {
            let mut shown = HashSet::new();
            loop {
                thread::sleep(Duration::from_secs(90));
                let Some(state) = weak.upgrade() else { break };
                let app = Backend(state);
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

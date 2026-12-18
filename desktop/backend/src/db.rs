use super::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::fs;

pub fn open(file: &Path) -> Result<Connection> {
    let dir = file.parent().unwrap();
    ensure!(
        !dir.is_symlink() && !file.is_symlink(),
        "Expected a dedicated data folder and regular file."
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let meta = dir.metadata()?;
        // Never change permissions of a shared directory named by an override.
        ensure!(
            meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
            "Use a private data folder (mode 0700)."
        );
        let f = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(file)?;
        ensure!(
            f.metadata()?.is_file() && f.metadata()?.nlink() == 1,
            "Expected a regular database file."
        );
        f.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(dir)?;
    let mut db = Connection::open(file)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA journal_mode=WAL; PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;")?;
    let tx = db.transaction()?;
    tx.execute_batch(include_str!("schema.sql"))?;
    for col in ["position", "duration"] {
        if !tx.column_exists(None, "history", col)? {
            tx.execute_batch(&format!(
                "ALTER TABLE history ADD COLUMN {col} REAL NOT NULL DEFAULT 0"
            ))?;
        }
    }
    tx.commit()?;
    Ok(db)
}

fn settings(db: &Connection) -> Result<Value> {
    let mut result = json!({"fast_mode":false,"notify_live":true,"quiet_hours":null,"player_volume":1,"playback_rate":1,"anime_sub_pref":"sub","anime_auto_skip":false,"subtitle_style":{}});
    let mut stmt = db.prepare("SELECT value FROM settings WHERE key=?")?;
    for (k, v) in result.as_object_mut().unwrap() {
        if let Some(raw) = stmt.query_row([k], |r| r.get::<_, String>(0)).optional()?
            && let Ok(parsed) = serde_json::from_str(&raw)
        {
            *v = parsed
        }
    }
    Ok(result)
}
fn valid(key: &str, v: &Value) -> bool {
    match key {
        "fast_mode" | "notify_live" | "anime_auto_skip" => v.is_boolean(),
        "quiet_hours" => {
            v.is_null()
                || v.as_array().is_some_and(|a| {
                    a.len() == 2
                        && a[0] != a[1]
                        && a.iter().all(|n| matches!(n.as_u64(), Some(0..=23)))
                })
        }
        "anime_sub_pref" => matches!(v.as_str(), Some("sub" | "dub")),
        "player_volume" => v.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)),
        "playback_rate" => v.as_f64().is_some_and(|v| (0.1..=8.0).contains(&v)),
        "subtitle_style" => v.is_object() && v.to_string().len() < 2048,
        _ => false,
    }
}
fn saved(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    let mut item = serde_json::from_str::<Value>(&row.get::<_, String>(0)?).unwrap_or_default();
    if item.is_object() {
        item["saved_at"] = json!(row.get::<_, i64>(1)?);
    }
    Ok(item)
}
fn clean(mut item: Value) -> Result<Value> {
    ensure!(
        !item.s("id").is_empty()
            && !item.s("platform").is_empty()
            && item.to_string().len() <= 1024 * 1024,
        "Invalid item."
    );
    for key in ["url", "thumbnail"] {
        let s = item.s(key).trim();
        let local = s.starts_with('/') && !s.starts_with("//") && !s.starts_with("/\\");
        let web = url::Url::parse(s).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.username().is_empty()
                && u.password().is_none()
        });
        if !local && !web {
            item.as_object_mut().unwrap().remove(key);
        }
    }
    Ok(item)
}
impl Backend {
    pub(super) fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.db.lock().unwrap()
    }
    pub(super) fn channels(&self) -> Result<Vec<Value>> {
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

    pub(super) fn subscribe(&self, c: &Value) -> Result<Value> {
        let db = self.db();
        let n = db.execute(
            "INSERT INTO subscriptions(platform,source_id,display_name,thumbnail,added_at)
             VALUES('youtube',?,?,?,unixepoch()) ON CONFLICT(platform,source_id) DO NOTHING",
            params![c.s("channel_id"), c.s("title"), c.s("thumbnail")],
        )?;
        ensure!(n == 1, "Already subscribed.");
        self.0.videos.clear();
        Ok(json!({
            "id": db.last_insert_rowid(), "platform": "youtube", "source_id": c["channel_id"],
            "display_name": c["title"], "thumbnail": c["thumbnail"]
        }))
    }

    pub(super) fn history(&self, unfinished: bool) -> Result<Vec<Value>> {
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

    pub(super) fn resume(&self) -> Result<Value> {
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

    pub(super) fn local(&self, m: &str, p: &[&str], q: &Query, b: &Value) -> Result<Value> {
        match (m, p) {
            ("GET", ["settings"]) => settings(&self.db()),
            ("PUT", ["settings"]) => {
                let mut db = self.db();
                let tx = db.transaction()?;
                for (k, v) in b
                    .as_object()
                    .ok_or_else(|| anyhow::anyhow!("Invalid settings."))?
                {
                    ensure!(valid(k, v), "Invalid desktop setting.");
                    tx.execute(
                        "INSERT OR REPLACE INTO settings(key,value) VALUES(?,?)",
                        params![k, v.to_string()],
                    )?;
                }
                tx.commit()?;
                settings(&db)
            }
            ("GET", ["data"]) => {
                let db = self.db();
                let counts = db.query_row(
                    "SELECT (SELECT count(*) FROM history),
                            (SELECT count(*) FROM saved),
                            (SELECT count(*) FROM subscriptions WHERE platform='youtube')",
                    [],
                    |r| {
                        Ok(json!({
                            "watched": r.get::<_, i64>(0)?,
                            "saved": r.get::<_, i64>(1)?,
                            "subscriptions": r.get::<_, i64>(2)?
                        }))
                    },
                )?;
                Ok(json!({"counts":counts,"path":self.0.file,"size":self.0.file.metadata()?.len()}))
            }
            ("GET", ["subscriptions"]) => Ok(json!({"youtube":self.channels()?})),
            ("DELETE", ["subscriptions", sid]) => {
                ensure!(
                    self.db().execute(
                        "DELETE FROM subscriptions WHERE platform='youtube' AND id=?",
                        [id(sid)?]
                    )? == 1,
                    "Unknown channel."
                );
                self.0.videos.clear();
                Ok(json!({"deleted":true}))
            }
            ("GET", ["history"]) => Ok(json!({"items":self.history(false)?})),
            ("DELETE", ["history"]) => {
                let item = q.arg("item_id");
                ensure!(
                    !item.is_empty() || q.arg("platform") == "youtube",
                    "Choose a history item or platform."
                );
                let n = self.db().execute(
                    "DELETE FROM history WHERE platform='youtube' AND (?1='' OR item_id=?1)",
                    [item],
                )?;
                self.0.videos.clear();
                Ok(json!({"cleared":n}))
            }
            ("POST", ["history"]) => {
                if self.private() {
                    return Ok(json!({"recorded":false}));
                }
                let i = clean(b["item"].clone())?;
                let db = self.db();
                if self.private() {
                    return Ok(json!({"recorded":false}));
                }
                db.execute(
                    "INSERT INTO history(platform,item_id,title,source_id,source_name,thumbnail,url,watched_at)
                     VALUES(?,?,?,?,?,?,?,unixepoch())
                     ON CONFLICT(item_id) DO UPDATE SET
                         watch_count=watch_count+1, watched_at=excluded.watched_at,
                         title=excluded.title, source_id=excluded.source_id,
                         source_name=excluded.source_name, thumbnail=excluded.thumbnail,
                         url=excluded.url",
                    params![i.s("platform"), i.s("id"), i.s("title"), i["extra"].s("channel_id"),
                            i.s("source"), i.s("thumbnail"), i.s("url")],
                )?;
                Ok(json!({"recorded":true}))
            }
            ("GET", ["progress"]) => {
                let db = self.db();
                let mut stmt =
                    db.prepare("SELECT item_id,position,duration FROM history WHERE duration>0")?;
                let mut map = json!({});
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    map[r.get::<_, String>(0)?] =
                        json!({"position":r.get::<_,f64>(1)?,"duration":r.get::<_,f64>(2)?});
                }
                Ok(json!({"progress":map}))
            }
            ("POST", ["progress"]) => {
                if self.private() {
                    return Ok(json!({"saved":false}));
                }
                let item = b.s("item_id");
                let (Some(pos), Some(dur)) = (b["position"].as_f64(), b["duration"].as_f64())
                else {
                    bail!("Invalid playback time.")
                };
                ensure!(
                    !item.is_empty() && pos >= 0. && dur >= 0.,
                    "Invalid progress."
                );
                let anime = item.starts_with("anime:");
                {
                    let db = self.db();
                    if self.private() {
                        return Ok(json!({"saved":false}));
                    }
                    db.execute(
                        "INSERT INTO history(platform,item_id,position,duration,watched_at,watch_count)
                         VALUES(?,?,?,?,unixepoch(),0)
                         ON CONFLICT(item_id) DO UPDATE SET
                             position=excluded.position, duration=excluded.duration",
                        params![if anime { "anime" } else { "youtube" }, item, pos, dur],
                    )?;
                }
                if anime && dur > 0. && pos / dur >= 0.8 {
                    self.sync_episode(item)
                }
                Ok(json!({"saved":true}))
            }
            ("GET", ["saved"]) => {
                let db = self.db();
                let mut stmt = db
                    .prepare("SELECT payload,saved_at FROM saved ORDER BY saved_at DESC,id DESC")?;
                let items = stmt
                    .query_map([], saved)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(json!({"items":items}))
            }
            ("POST", ["saved"]) => {
                let i = clean(b["item"].clone())?;
                let at = i
                    .i("saved_at")
                    .filter(|n| (1..=now()).contains(n))
                    .unwrap_or_else(now);
                self.db().execute(
                    "INSERT INTO saved(platform,item_id,payload,saved_at) VALUES(?,?,?,?)
                     ON CONFLICT(item_id) DO UPDATE SET payload=excluded.payload",
                    params![i.s("platform"), i.s("id"), i.to_string(), at],
                )?;
                Ok(json!({"saved":true}))
            }
            ("PATCH", ["saved", item]) => {
                let mut db = self.db();
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let mut v = tx.query_row(
                    "SELECT payload,saved_at FROM saved WHERE item_id=?",
                    [item],
                    saved,
                )?;
                let obj = v
                    .as_object_mut()
                    .ok_or_else(|| anyhow::anyhow!("Invalid saved item."))?;
                if let Some(s) = b["note"].as_str() {
                    if s.trim().is_empty() {
                        obj.remove("note");
                    } else {
                        obj.insert(
                            "note".into(),
                            json!(s.trim().chars().take(2000).collect::<String>()),
                        );
                    }
                } else if let Some(done) = b["done"].as_bool() {
                    if done {
                        obj.insert("done_at".into(), json!(now()));
                    } else {
                        obj.remove("done_at");
                    }
                } else {
                    bail!("Expected a note or done flag.")
                }
                tx.execute(
                    "UPDATE saved SET payload=? WHERE item_id=?",
                    params![v.to_string(), item],
                )?;
                tx.commit()?;
                Ok(v)
            }
            ("DELETE", ["saved", item]) => Ok(
                json!({"removed":self.db().execute("DELETE FROM saved WHERE item_id=?",[item])?==1}),
            ),
            _ => bail!("Unknown desktop request."),
        }
    }
}

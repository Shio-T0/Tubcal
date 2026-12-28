//! What the phone and the computer keep in step: the channels you follow, and your
//! places in videos.

use crate::api::{Get, api};
use crate::pool;
use crate::share::{Records, Shared, places_taken};
use rusqlite::params;
use serde_json::json;

pub static SHARED: Shared = Shared {
    kinds: &["videos.channels", "videos.places"],
    all: |kind| match kind {
        "videos.channels" => channels().map_err(|e| e.to_string()),
        _ => api().places("youtube").map_err(|e| e.to_string()),
    },
    take: |kind, changes| match kind {
        "videos.channels" => take(changes).map_err(|e| e.to_string()),
        _ => api().take_places("youtube", changes).map_err(|e| e.to_string()),
    },
    taken: |kind| match kind {
        "videos.channels" => pool::bg(|| api().post("/refresh?scope=youtube", &json!({})), |_| super::subs_changed(|| {})),
        _ => places_taken(),
    },
};

fn channels() -> rusqlite::Result<Records> {
    let db = api().db();
    let mut stmt = db.prepare("SELECT source_id, display_name, thumbnail, added_at FROM subscriptions WHERE platform='youtube'")?;
    let rows = stmt.query_map([], |r| {
        let id: String = r.get(0)?;
        let v = json!({ "id": id, "title": r.get::<_, String>(1)?, "thumbnail": r.get::<_, Option<String>>(2)?.unwrap_or_default(), "at": r.get::<_, i64>(3)? });
        Ok((id, v))
    })?;
    rows.collect()
}

fn take(changes: &Records) -> rusqlite::Result<()> {
    let mut db = api().db();
    let tx = db.transaction()?;
    for (id, v) in changes {
        let known = id.len() == 24 && id.starts_with("UC") && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
        if v.is_null() {
            tx.execute("DELETE FROM subscriptions WHERE platform='youtube' AND source_id=?", [id])?;
        } else if known && !v.s("title").is_empty() {
            let picture = Some(v.s("thumbnail")).filter(|p| p.starts_with("https://"));
            tx.execute(
                "INSERT INTO subscriptions(platform,source_id,display_name,thumbnail,added_at) VALUES('youtube',?,?,?,?)
                 ON CONFLICT(platform,source_id) DO UPDATE SET display_name=excluded.display_name, thumbnail=coalesce(excluded.thumbnail,thumbnail)",
                params![id, v.s("title"), picture, v.i("at").filter(|t| *t > 0).unwrap_or_else(crate::fmt::now)],
            )?;
        }
    }
    tx.commit()
}

//! What every room shares, as records for a phone that's kept in step with this
//! computer: what you saved, and how far you got in what you play. A record's name
//! is the thing's own id, the same everywhere.

use crate::db::{clean, saved};
use crate::{Backend, Get};
use anyhow::Result;
use rusqlite::params;
use serde_json::{Map, Value, json};

pub type Records = Map<String, Value>;

impl Backend {
    pub fn saved_records(&self) -> Result<Records> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT payload,saved_at FROM saved")?;
        let rows = stmt.query_map([], saved)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().filter(|v| v.is_object()).map(|v| (v.s("id").to_string(), v)).collect())
    }

    /// Null is one that was taken off.
    pub fn take_saved(&self, changes: &Records) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        for (id, v) in changes {
            if v.is_null() {
                tx.execute("DELETE FROM saved WHERE item_id=?", [id])?;
                continue;
            }
            // what can't be kept here is passed over: it isn't there afterwards
            let Ok(mut i) = clean(v.clone()) else { continue };
            if i.s("id") != id {
                continue;
            }
            let at = i.i("saved_at").filter(|n| *n > 0).unwrap_or_else(crate::now);
            if let Some(o) = i.as_object_mut() {
                o.remove("saved_at");
            }
            tx.execute(
                "INSERT INTO saved(platform,item_id,payload,saved_at) VALUES(?,?,?,?)
                 ON CONFLICT(item_id) DO UPDATE SET payload=excluded.payload, saved_at=excluded.saved_at",
                params![i.s("platform"), id, i.to_string(), at],
            )?;
        }
        Ok(tx.commit()?)
    }

    /// Your places in what one service plays: `youtube`, `anime`.
    pub fn places(&self, platform: &str) -> Result<Records> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT item_id, title, source_id, source_name, thumbnail, url, position, duration, watched_at
             FROM history WHERE platform=? AND duration>0",
        )?;
        let rows = stmt.query_map([platform], |r| {
            let text = |i| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
            let id = text(0)?;
            let extra = match id.split(':').collect::<Vec<_>>()[..] {
                ["anime", show, n] => json!({ "anilist_id": show.parse::<i64>().ok(), "episode": n.parse::<i64>().ok(), "show": text(3)?, "cover": text(4)? }),
                _ => json!({ "video_id": id.trim_start_matches("yt:"), "channel_id": text(2)? }),
            };
            let item = json!({ "id": id, "platform": platform, "title": text(1)?, "source": text(3)?, "thumbnail": text(4)?, "url": text(5)?, "extra": extra });
            // whole seconds: a place isn't another one for a hair's breadth
            let v = json!({ "item": item, "position": r.get::<_, f64>(6)?.round(), "duration": r.get::<_, f64>(7)?.round(), "at": r.get::<_, i64>(8)? });
            Ok((id, v))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn take_places(&self, platform: &str, changes: &Records) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let first = if platform == "anime" { "anime:" } else { "yt:" };
        for (id, v) in changes.iter().filter(|(id, _)| id.starts_with(first) && id.len() < 200) {
            if v.is_null() {
                tx.execute("DELETE FROM history WHERE item_id=? AND platform=?", [id, platform])?;
                continue;
            }
            let num = |k: &str| v[k].as_f64().filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(0.0);
            let mut i = v["item"].clone();
            i["id"] = json!(id);
            i["platform"] = json!(platform);
            let Ok(i) = clean(i) else { continue };
            // the words stay what they were when the other side knows none
            tx.execute(
                "INSERT INTO history(platform,item_id,title,source_id,source_name,thumbnail,url,position,duration,watched_at)
                 VALUES(?,?,?,?,?,?,?,?,?,?)
                 ON CONFLICT(item_id) DO UPDATE SET
                     position=excluded.position, duration=excluded.duration, watched_at=excluded.watched_at,
                     title=coalesce(nullif(excluded.title,''),title), source_id=coalesce(nullif(excluded.source_id,''),source_id),
                     source_name=coalesce(nullif(excluded.source_name,''),source_name), thumbnail=coalesce(nullif(excluded.thumbnail,''),thumbnail),
                     url=coalesce(nullif(excluded.url,''),url)",
                params![platform, id, i.s("title"), i["extra"].s("channel_id"), i.s("source"), i.s("thumbnail"), i.s("url"),
                        num("position"), num("duration"), v["at"].as_i64().filter(|t| *t > 0).unwrap_or_else(crate::now)],
            )?;
        }
        Ok(tx.commit()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_that_goes_over_comes_back_the_same() {
        let (a, b) = (crate::testing::Temp::new(), crate::testing::Temp::new());
        let (a, b) = (a.open(), b.open());
        a.post("/saved", &json!({ "item": { "id": "news:1", "platform": "news", "title": "A story", "url": "https://example.org/a", "note": "read it", "extra": { "kind": "article" } } })).unwrap();
        a.post("/history", &json!({ "item": { "id": "yt:abc", "platform": "youtube", "title": "A video", "source": "Someone", "url": "https://www.youtube.com/watch?v=abc", "extra": { "channel_id": "UC1" } } })).unwrap();
        a.post("/progress", &json!({ "item_id": "yt:abc", "position": 61.4, "duration": 100.0 })).unwrap();
        a.post("/progress", &json!({ "item_id": "anime:21:5", "position": 9.0, "duration": 1400.0 })).unwrap();
        b.take_saved(&a.saved_records().unwrap()).unwrap();
        assert_eq!(a.saved_records().unwrap(), b.saved_records().unwrap());
        for p in ["youtube", "anime"] {
            let all = a.places(p).unwrap();
            assert_eq!(all.len(), 1);
            b.take_places(p, &all).unwrap();
            assert_eq!(all, b.places(p).unwrap(), "{p}");
        }
        assert_eq!(b.places("anime").unwrap()["anime:21:5"]["item"]["extra"]["episode"], 5);
        // a place told by a side that doesn't know the words
        b.take_places("youtube", json!({ "yt:abc": { "position": 70, "duration": 100, "at": 1_800_000_000 }, "film:1": { "position": 1, "duration": 2 }, "anime:1:1": {} }).as_object().unwrap()).unwrap();
        let v = b.places("youtube").unwrap();
        assert_eq!((v.len(), &v["yt:abc"]["item"]["title"], &v["yt:abc"]["position"]), (1, &json!("A video"), &json!(70.0)));
        // gone, and what isn't what it says it is
        b.take_saved(json!({ "news:1": null, "x": { "id": "y", "platform": "news" }, "z": 5 }).as_object().unwrap()).unwrap();
        b.take_places("youtube", json!({ "yt:abc": null }).as_object().unwrap()).unwrap();
        assert!(b.saved_records().unwrap().is_empty() && b.places("youtube").unwrap().is_empty());
        // an address that could do something is dropped, as when it's saved by hand
        b.take_saved(json!({ "w": { "id": "w", "platform": "web", "url": "javascript:alert(1)" } }).as_object().unwrap()).unwrap();
        assert!(b.saved_records().unwrap()["w"].get("url").is_none());
    }
}

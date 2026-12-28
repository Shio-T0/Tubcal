//! What the phone and the computer keep in step: the shows you follow and how each
//! plays, how far you are in their episodes, what's up next, and the moments you
//! marked. A record's name is made of what's the same everywhere (the feed's address
//! and the episode's own id), never of a number from this database.
use super::*;
use serde_json::{Map, json};

type Records = Map<String, Value>;
const PART: char = '\n';

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

impl Shelf {
    pub const SHARES: [&'static str; 4] = [
        "podcasts.shows",
        "podcasts.places",
        "podcasts.queue",
        "podcasts.marks",
    ];

    /// Every record of a kind, by name.
    pub fn shares(&self, kind: &str) -> Result<Records, String> {
        let rows: Vec<(String, Value)> = match kind {
            "podcasts.shows" => self.many(
                "SELECT feed_url, title, image, followed_at, speed, trim_silence, even_voice, skip_start,
                        skip_end, oldest_first
                 FROM podcasts WHERE followed_at IS NOT NULL",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        json!({
                            "title": r.get::<_, String>(1)?, "image": r.get::<_, String>(2)?, "at": r.get::<_, i64>(3)?,
                            "speed": r.get::<_, Option<f64>>(4)?, "trim": r.get::<_, Option<bool>>(5)?,
                            "even": r.get::<_, Option<bool>>(6)?, "skip_start": r.get::<_, f64>(7)?,
                            "skip_end": r.get::<_, f64>(8)?, "oldest_first": r.get::<_, bool>(9)?,
                        }),
                    ))
                },
            )?,
            "podcasts.places" => self.many(
                "SELECT p.feed_url, e.guid, e.position, e.duration, e.played_at, e.heard_at
                 FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id
                 WHERE e.played_at>0 OR e.heard_at>0",
                [],
                |r| {
                    let name = format!("{}{PART}{}", r.get::<_, String>(0)?, r.get::<_, String>(1)?);
                    // whole seconds: a place isn't another one for a hair's breadth
                    Ok((
                        name,
                        json!({
                            "position": r.get::<_, f64>(2)?.round(), "duration": r.get::<_, f64>(3)?.round(),
                            "played": r.get::<_, i64>(4)?, "heard": r.get::<_, i64>(5)?,
                        }),
                    ))
                },
            )?,
            "podcasts.queue" => {
                let items = self.many(
                    "SELECT p.feed_url, e.guid FROM podcast_queue n JOIN podcast_episodes e ON e.id=n.episode_id
                     JOIN podcasts p ON p.id=e.podcast_id ORDER BY n.place, n.rowid",
                    [],
                    |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?])),
                )?;
                vec![("queue".into(), json!({ "items": items }))]
            }
            "podcasts.marks" => self.many(
                "SELECT p.feed_url, e.guid, m.made_at, m.at, m.note, m.said FROM podcast_marks m
                 JOIN podcast_episodes e ON e.id=m.episode_id JOIN podcasts p ON p.id=e.podcast_id",
                [],
                |r| {
                    let (feed, guid): (String, String) = (r.get(0)?, r.get(1)?);
                    let (made, at): (i64, f64) = (r.get(2)?, r.get(3)?);
                    Ok((
                        format!("{feed}{PART}{guid}{PART}{made}{PART}{}", at.round()),
                        json!({ "at": at, "note": r.get::<_, String>(4)?, "said": r.get::<_, String>(5)? }),
                    ))
                },
            )?,
            _ => return Err(format!("Podcasts doesn't share {kind}.")),
        };
        Ok(rows.into_iter().collect())
    }

    /// Records that changed on the other side; `null` is one that's gone there. What
    /// can't be placed here (a show whose feed doesn't answer) is left out: it isn't
    /// in `shares` afterwards, and comes again.
    pub fn take(&self, kind: &str, changes: &Records) -> Result<(), String> {
        match kind {
            "podcasts.shows" => changes.iter().for_each(|(feed, v)| _ = self.take_show(feed, v)),
            "podcasts.places" => {
                for (name, v) in changes {
                    let Some((feed, guid)) = name.split_once(PART) else { continue };
                    let Some(id) = self.known(feed, guid) else { continue };
                    self.change(
                        "UPDATE podcast_episodes SET position=?, played_at=?, heard_at=?, fresh=0,
                         duration=CASE WHEN ?>0 THEN ? ELSE duration END WHERE id=?",
                        params![
                            v["position"].as_f64().unwrap_or(0.),
                            v["played"].as_i64().unwrap_or(0),
                            v["heard"].as_i64().unwrap_or(0),
                            v["duration"].as_f64().unwrap_or(0.),
                            v["duration"].as_f64().unwrap_or(0.),
                            id
                        ],
                    )?;
                }
            }
            "podcasts.queue" => {
                let Some(v) = changes.get("queue") else { return Ok(()) };
                let empty = Vec::new();
                let items = v["items"].as_array().unwrap_or(&empty);
                let ids: Vec<i64> = items
                    .iter()
                    .filter_map(|x| self.known(x[0].as_str()?, x[1].as_str()?))
                    .collect();
                self.podcast_queue_set(&ids)?;
            }
            "podcasts.marks" => {
                for (name, v) in changes {
                    let parts: Vec<&str> = name.split(PART).collect();
                    let [feed, guid, made, at] = parts[..] else { continue };
                    let Some(id) = self.known(feed, guid) else { continue };
                    let made: i64 = made.parse().unwrap_or(0);
                    let at: f64 = at.parse().unwrap_or(0.);
                    let here = "episode_id=?1 AND made_at=?2 AND abs(at-?3)<1.0";
                    if v.is_null() {
                        self.change(
                            &format!("DELETE FROM podcast_marks WHERE {here}"),
                            params![id, made, at],
                        )?;
                        continue;
                    }
                    let n = self.change(
                        &format!("UPDATE podcast_marks SET note=?4, said=?5 WHERE {here}"),
                        params![id, made, at, text(v, "note"), text(v, "said")],
                    )?;
                    if n == 0 {
                        self.change(
                            "INSERT INTO podcast_marks(episode_id,at,note,said,made_at) VALUES(?,?,?,?,?)",
                            params![id, v["at"].as_f64().unwrap_or(at), text(v, "note"), text(v, "said"), made],
                        )?;
                    }
                }
            }
            _ => return Err(format!("Podcasts doesn't share {kind}.")),
        }
        Ok(())
    }

    fn take_show(&self, feed: &str, v: &Value) -> Result<(), String> {
        if v.is_null() {
            let id: Option<i64> = self.many("SELECT id FROM podcasts WHERE feed_url=?", [feed], |r| r.get(0))?.pop();
            return id.map_or(Ok(()), |id| self.podcast_follow(id, false));
        }
        // you gave this address yourself, on the other side
        let id = self.podcast_open(feed, true)?;
        self.podcast_follow(id, true)?;
        for c in [
            Choice::Speed(v["speed"].as_f64()),
            Choice::TrimSilence(v["trim"].as_bool()),
            Choice::EvenVoice(v["even"].as_bool()),
            Choice::SkipStart(v["skip_start"].as_f64().unwrap_or(0.)),
            Choice::SkipEnd(v["skip_end"].as_f64().unwrap_or(0.)),
            Choice::OldestFirst(v["oldest_first"].as_bool().unwrap_or(false)),
        ] {
            self.podcast_choose(id, &c)?;
        }
        Ok(())
    }

    /// An episode by its feed and its own id, if the show is here.
    fn known(&self, feed: &str, guid: &str) -> Option<i64> {
        self.many(
            "SELECT e.id FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id
             WHERE p.feed_url=? AND e.guid=?",
            params![feed, guid],
            |r| r.get(0),
        )
        .ok()?
        .pop()
    }
}

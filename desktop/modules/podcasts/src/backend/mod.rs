//! Podcasts: the shows you follow, their episodes, where you stopped in each,
//! what's up next, the moments you marked and the episodes kept on this
//! computer. All of it lives in Tubcal's database, the kept audio in a folder
//! beside it. Everything here blocks: the app calls it off the interface.
use rusqlite::{Connection, OptionalExtension, Row, params};

mod directory;
mod feed;
mod fetch;
mod keep;
mod share;
mod words;
pub use directory::{Found, FoundEpisode, GENRES};
use fetch::Track;
pub use tubcal_core::backend::kit::*;
pub use words::{Chapter, Line, plain};

/// Podcasts, as the room asks for them.
#[derive(Clone)]
pub struct Shelf(Backend);
impl std::ops::Deref for Shelf {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        &self.0
    }
}
struct Tables;
impl Service for Tables {
    fn answer(
        &self,
        _app: &Backend,
        _method: &str,
        _parts: &[&str],
        _q: &Query,
        _b: &Value,
    ) -> Option<Result<Value>> {
        None
    }
}
impl Shelf {
    pub fn add(app: &Backend) -> Result<Self, String> {
        app.add(include_str!("schema.sql"), Arc::new(Tables))?;
        Ok(Self(app.clone()))
    }
}

const EXTENSIONS: [&str; 13] = [
    "mp3", "m4a", "m4b", "aac", "ogg", "oga", "opus", "flac", "wav", "mp4", "m4v", "mov", "webm",
];
const DAY: i64 = 86_400;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Show {
    pub id: i64,
    pub feed_url: String,
    pub title: String,
    pub author: String,
    pub about: String,
    pub image: String,
    pub site: String,
    pub serial: bool,
    pub explicit: bool,
    pub followed: bool,
    pub checked_at: i64,
    /// Why the last look at its feed didn't work, or nothing.
    pub error: String,
    /// None: as usual.
    pub speed: Option<f64>,
    pub trim_silence: Option<bool>,
    pub even_voice: Option<bool>,
    pub skip_start: f64,
    pub skip_end: f64,
    pub keep_newest: i64,
    pub oldest_first: bool,
    pub episodes: i64,
    pub unheard: i64,
    pub fresh: i64,
    pub latest_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Episode {
    pub id: i64,
    pub podcast_id: i64,
    pub show: String,
    pub title: String,
    pub link: String,
    /// Its own picture, or the show's.
    pub image: String,
    /// The beginning of its notes, on one line.
    pub gist: String,
    pub published_at: i64,
    pub duration: f64,
    pub season: i64,
    pub number: i64,
    pub kind: String,
    pub position: f64,
    pub played_at: i64,
    pub heard: bool,
    pub fresh: bool,
    pub queued: bool,
    pub kept: bool,
    pub kept_at: i64,
    pub bytes: i64,
    pub transcript: bool,
    pub marks: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub id: i64,
    pub episode_id: i64,
    pub at: f64,
    pub note: String,
    /// What was being said, when the show has a transcript.
    pub said: String,
    pub made_at: i64,
    pub episode: String,
    pub show: String,
    pub image: String,
}

/// What to list of a show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub words: String,
    pub unheard: bool,
    pub oldest_first: bool,
}

/// One thing to change about how a show plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Speed(Option<f64>),
    TrimSilence(Option<bool>),
    EvenVoice(Option<bool>),
    SkipStart(f64),
    SkipEnd(f64),
    KeepNewest(i64),
    OldestFirst(bool),
}

const SHOW: &str = "SELECT p.id, p.feed_url, p.title, p.author, p.about, p.image, p.site,
    p.serial, p.explicit, p.followed_at IS NOT NULL, p.checked_at, p.error, p.speed,
    p.trim_silence, p.even_voice, p.skip_start, p.skip_end, p.keep_newest, p.oldest_first,
    (SELECT count(*) FROM podcast_episodes e WHERE e.podcast_id=p.id),
    (SELECT count(*) FROM podcast_episodes e WHERE e.podcast_id=p.id AND e.heard_at=0),
    (SELECT count(*) FROM podcast_episodes e WHERE e.podcast_id=p.id AND e.fresh=1),
    (SELECT coalesce(max(published_at),0) FROM podcast_episodes e WHERE e.podcast_id=p.id)
    FROM podcasts p";

fn show(r: &Row) -> rusqlite::Result<Show> {
    Ok(Show {
        id: r.get(0)?,
        feed_url: r.get(1)?,
        title: r.get(2)?,
        author: r.get(3)?,
        about: r.get(4)?,
        image: r.get(5)?,
        site: r.get(6)?,
        serial: r.get(7)?,
        explicit: r.get(8)?,
        followed: r.get(9)?,
        checked_at: r.get(10)?,
        error: r.get(11)?,
        speed: r.get(12)?,
        trim_silence: r.get(13)?,
        even_voice: r.get(14)?,
        skip_start: r.get(15)?,
        skip_end: r.get(16)?,
        keep_newest: r.get(17)?,
        oldest_first: r.get(18)?,
        episodes: r.get(19)?,
        unheard: r.get(20)?,
        fresh: r.get(21)?,
        latest_at: r.get(22)?,
    })
}

const EPISODE: &str = "SELECT e.id, e.podcast_id, p.title, e.title, e.link,
    CASE WHEN e.image='' THEN p.image ELSE e.image END, substr(e.notes,1,1200),
    e.published_at, e.duration, e.season, e.number, e.kind, e.position, e.played_at,
    e.heard_at>0, e.fresh, EXISTS(SELECT 1 FROM podcast_queue q WHERE q.episode_id=e.id),
    e.file<>'', e.kept_at, CASE WHEN e.file='' THEN e.audio_bytes ELSE e.file_bytes END,
    e.transcript_url<>'', (SELECT count(*) FROM podcast_marks m WHERE m.episode_id=e.id)
    FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id";

fn gist(notes: &str) -> String {
    let words = plain(notes);
    // a tag cut off by substr
    let words = words.split('<').next().unwrap_or_default();
    let line = words
        .split_whitespace()
        // lines drawn with dashes or stars
        .filter(|w| w.chars().count() < 4 || w.chars().any(char::is_alphanumeric))
        .collect::<Vec<_>>()
        .join(" ");
    line.chars().take(280).collect()
}

fn episode(r: &Row) -> rusqlite::Result<Episode> {
    Ok(Episode {
        id: r.get(0)?,
        podcast_id: r.get(1)?,
        show: r.get(2)?,
        title: r.get(3)?,
        link: r.get(4)?,
        image: r.get(5)?,
        gist: gist(&r.get::<_, String>(6)?),
        published_at: r.get(7)?,
        duration: r.get(8)?,
        season: r.get(9)?,
        number: r.get(10)?,
        kind: r.get(11)?,
        position: r.get(12)?,
        played_at: r.get(13)?,
        heard: r.get(14)?,
        fresh: r.get(15)?,
        queued: r.get(16)?,
        kept: r.get(17)?,
        kept_at: r.get(18)?,
        bytes: r.get(19)?,
        transcript: r.get(20)?,
        marks: r.get(21)?,
    })
}

const MARK: &str = "SELECT m.id, m.episode_id, m.at, m.note, m.said, m.made_at, e.title, p.title,
    CASE WHEN e.image='' THEN p.image ELSE e.image END
    FROM podcast_marks m JOIN podcast_episodes e ON e.id=m.episode_id
    JOIN podcasts p ON p.id=e.podcast_id";

fn mark(r: &Row) -> rusqlite::Result<Mark> {
    Ok(Mark {
        id: r.get(0)?,
        episode_id: r.get(1)?,
        at: r.get(2)?,
        note: r.get(3)?,
        said: r.get(4)?,
        made_at: r.get(5)?,
        episode: r.get(6)?,
        show: r.get(7)?,
        image: r.get(8)?,
    })
}

/// A show as its feed was last told to us, for looking at it again.
struct Source {
    feed_url: String,
    at_home: bool,
    etag: String,
    modified: String,
}

impl Source {
    fn home(&self) -> Option<String> {
        self.at_home.then(|| fetch::host(&self.feed_url)).flatten()
    }
}

/// Put what a feed says about a show and its episodes in the database.
/// Returns the show and the episodes that weren't there before and are recent.
fn store(
    db: &mut Connection,
    source: &Source,
    known: Option<i64>,
    p: &feed::Parsed,
) -> Result<(i64, Vec<i64>)> {
    let tx = db.transaction()?;
    let id = match known {
        Some(id) => {
            tx.execute(
                "UPDATE podcasts SET feed_url=?2, at_home=?3, title=?4, author=?5, about=?6,
                    image=CASE WHEN ?7='' THEN image ELSE ?7 END, site=?8, language=?9,
                    serial=?10, explicit=?11, etag=?12, modified=?13, checked_at=unixepoch(),
                    error='' WHERE id=?1",
                params![
                    id,
                    source.feed_url,
                    source.at_home,
                    p.title,
                    p.author,
                    p.about,
                    p.image,
                    p.site,
                    p.language,
                    p.serial,
                    p.explicit,
                    source.etag,
                    source.modified
                ],
            )?;
            id
        }
        None => {
            tx.execute(
                "INSERT INTO podcasts(feed_url,at_home,title,author,about,image,site,language,
                    serial,explicit,oldest_first,etag,modified,checked_at,opened_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?9,?11,?12,unixepoch(),unixepoch())",
                params![
                    source.feed_url,
                    source.at_home,
                    p.title,
                    p.author,
                    p.about,
                    p.image,
                    p.site,
                    p.language,
                    p.serial,
                    p.explicit,
                    source.etag,
                    source.modified
                ],
            )?;
            tx.last_insert_rowid()
        }
    };
    let recent = now() - 30 * DAY;
    let mut arrived = Vec::new();
    {
        let mut by_guid =
            tx.prepare("SELECT id FROM podcast_episodes WHERE podcast_id=? AND guid=?")?;
        // the same episode under another guid: the show changed hosts
        let mut by_name = tx.prepare(
            "SELECT id FROM podcast_episodes WHERE podcast_id=? AND published_at=? AND title=?
             AND published_at>0",
        )?;
        let mut add = tx.prepare(
            "INSERT INTO podcast_episodes(podcast_id,guid,title,audio_url,audio_type,audio_bytes,
                link,image,published_at,duration,season,number,kind,transcript_url,
                transcript_type,chapters_url,chapters,notes)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )?;
        let mut change = tx.prepare(
            "UPDATE podcast_episodes SET guid=?2, title=?3, audio_url=?4, audio_type=?5,
                audio_bytes=?6, link=?7, image=?8, published_at=?9,
                duration=CASE WHEN duration>0 THEN duration ELSE ?10 END, season=?11, number=?12,
                kind=?13, transcript_url=?14, transcript_type=?15,
                chapters=CASE WHEN ?17<>'' THEN ?17 WHEN chapters_url<>?16 THEN '' ELSE chapters END,
                chapters_url=?16, notes=?18
             WHERE id=?1 AND (guid<>?2 OR title<>?3 OR audio_url<>?4 OR link<>?7 OR image<>?8
                OR published_at<>?9 OR transcript_url<>?14 OR chapters_url<>?16 OR notes<>?18)",
        )?;
        // oldest first, so a later row is a later episode
        for i in p.items.iter().rev() {
            let mut have: Option<i64> = by_guid
                .query_row(params![id, i.guid], |r| r.get(0))
                .optional()?;
            if have.is_none() {
                have = by_name
                    .query_row(params![id, i.published_at, i.title], |r| r.get(0))
                    .optional()?;
            }
            let chapters = if i.chapters.is_empty() {
                String::new()
            } else {
                words::chapters_store(&i.chapters)
            };
            let first = have.unwrap_or(id);
            let row = params![
                first,
                i.guid,
                i.title,
                i.audio,
                i.audio_type,
                i.audio_bytes,
                i.link,
                i.image,
                i.published_at,
                i.duration,
                i.season,
                i.number,
                i.kind,
                i.transcript,
                i.transcript_type,
                i.chapters_url,
                chapters,
                i.notes
            ];
            if have.is_some() {
                change.execute(row)?;
            } else {
                add.execute(row)?;
                if i.published_at > recent {
                    arrived.push(tx.last_insert_rowid());
                }
            }
        }
    }
    tx.commit()?;
    Ok((id, arrived))
}

/// Fetch and read a feed. A web page is asked for the feed it names, and a
/// feed that says it moved is read where it lives now.
fn ask(address: &str, typed: bool) -> Result<(Source, feed::Parsed)> {
    let mut address = address.trim().to_owned();
    if let Some(rest) = ["feed:", "podcast:", "pcast:", "itpc:"]
        .iter()
        .find_map(|s| address.strip_prefix(s))
    {
        address = if rest.starts_with("//") {
            format!("https:{rest}")
        } else {
            rest.to_owned()
        };
    } else if !address.contains("://") {
        address = format!("https://{address}");
    }
    let mut source = Source {
        feed_url: fetch::web(&address)
            .ok_or_else(|| anyhow::anyhow!("That isn't a web address."))?
            .to_string(),
        at_home: typed,
        etag: String::new(),
        modified: String::new(),
    };
    for _ in 0..3 {
        let got = fetch::feed(&source.feed_url, source.home().as_deref(), "", "")?;
        match feed::read(&got.body, &got.content_type, &got.url)? {
            feed::Read::Page(Some(link)) => {
                let same = fetch::host(&link) == fetch::host(&source.feed_url);
                source.at_home &= same;
                source.feed_url = link;
            }
            feed::Read::Page(None) => {
                bail!("That page doesn't name a podcast feed. Paste the feed's own address.")
            }
            feed::Read::Feed(p) => {
                source.etag = got.etag;
                source.modified = got.modified;
                if fetch::web(&p.moved).is_some()
                    && p.moved != source.feed_url
                    && let Ok(there) = fetch::feed(&p.moved, None, "", "")
                    && let Ok(feed::Read::Feed(new)) =
                        feed::read(&there.body, &there.content_type, &there.url)
                {
                    let source = Source {
                        feed_url: p.moved.clone(),
                        at_home: false,
                        etag: there.etag,
                        modified: there.modified,
                    };
                    return Ok((source, *new));
                }
                return Ok((source, *p));
            }
        }
    }
    bail!("That page doesn't lead to a podcast feed.")
}

impl Shelf {
    fn many<T>(
        &self,
        sql: &str,
        args: impl rusqlite::Params,
        f: fn(&Row) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, String> {
        let run = || -> Result<Vec<T>> {
            let db = self.db();
            let mut stmt = db.prepare(sql)?;
            let rows = stmt.query_map(args, f)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        run().map_err(|e| e.to_string())
    }
    fn change(&self, sql: &str, args: impl rusqlite::Params) -> Result<usize, String> {
        self.db().execute(sql, args).map_err(|e| e.to_string())
    }

    // ── shows ───────────────────────────────────────────────────────────────

    /// The shows you follow, by name.
    pub fn podcasts(&self) -> Result<Vec<Show>, String> {
        let sql =
            format!("{SHOW} WHERE p.followed_at IS NOT NULL ORDER BY p.title COLLATE NOCASE, p.id");
        self.many(&sql, [], show)
    }

    pub fn podcast(&self, id: i64) -> Result<Show, String> {
        let found = self.many(&format!("{SHOW} WHERE p.id=?"), [id], show)?;
        found
            .into_iter()
            .next()
            .ok_or_else(|| "That podcast isn't in Tubcal any more.".into())
    }

    /// Open a show by the address of its feed or its page: from the database
    /// when it's there, else from the web. `typed`: you gave the address
    /// yourself, so it may be a server on your own network.
    pub fn podcast_open(&self, address: &str, typed: bool) -> Result<i64, String> {
        self.open_podcast(address, typed).map_err(|e| e.to_string())
    }
    fn open_podcast(&self, address: &str, typed: bool) -> Result<i64> {
        let known = |url: &str| -> Result<Option<i64>> {
            let db = self.db();
            let id = db
                .query_row("SELECT id FROM podcasts WHERE feed_url=?", [url], |r| {
                    r.get(0)
                })
                .optional()?;
            if let Some(id) = id {
                db.execute("UPDATE podcasts SET opened_at=unixepoch() WHERE id=?", [id])?;
            }
            Ok(id)
        };
        if let Some(id) = known(address.trim())? {
            return Ok(id);
        }
        let (source, parsed) = ask(address, typed)?;
        if let Some(id) = known(&source.feed_url)? {
            return Ok(id);
        }
        Ok(store(&mut self.db(), &source, None, &parsed)?.0)
    }

    /// Follow a show or stop. The newest episode of a show you begin to follow
    /// counts as new, so there's something to start with.
    pub fn podcast_follow(&self, id: i64, on: bool) -> Result<(), String> {
        let db = self.db();
        let run = || -> rusqlite::Result<()> {
            if on {
                let n = db.execute(
                    "UPDATE podcasts SET followed_at=unixepoch() WHERE id=? AND followed_at IS NULL",
                    [id],
                )?;
                if n == 1 {
                    db.execute(
                        "UPDATE podcast_episodes SET fresh=1 WHERE heard_at=0 AND id=(
                            SELECT id FROM podcast_episodes WHERE podcast_id=? AND kind='full'
                            ORDER BY published_at DESC, id DESC LIMIT 1)",
                        [id],
                    )?;
                }
            } else {
                db.execute("UPDATE podcasts SET followed_at=NULL WHERE id=?", [id])?;
                db.execute(
                    "UPDATE podcast_episodes SET fresh=0 WHERE podcast_id=?",
                    [id],
                )?;
            }
            Ok(())
        };
        run().map_err(|e| e.to_string())
    }

    pub fn podcast_choose(&self, id: i64, choice: &Choice) -> Result<(), String> {
        let (column, value): (&str, rusqlite::types::Value) = match *choice {
            Choice::Speed(v) => ("speed", v.map(|v| v.clamp(0.5, 3.)).into()),
            Choice::TrimSilence(v) => ("trim_silence", v.into()),
            Choice::EvenVoice(v) => ("even_voice", v.into()),
            Choice::SkipStart(v) => ("skip_start", v.clamp(0., 600.).into()),
            Choice::SkipEnd(v) => ("skip_end", v.clamp(0., 600.).into()),
            Choice::KeepNewest(v) => ("keep_newest", v.clamp(0, 50).into()),
            Choice::OldestFirst(v) => ("oldest_first", v.into()),
        };
        let sql = format!("UPDATE podcasts SET {column}=? WHERE id=?");
        self.change(&sql, params![value, id]).map(|_| ())
    }

    /// Look at a show's feed again. Returns the episodes that are new.
    pub fn podcast_look(&self, id: i64) -> Result<Vec<i64>, String> {
        let looked = self.look(id);
        if let Err(e) = &looked {
            let _ = self.change(
                "UPDATE podcasts SET checked_at=unixepoch(), error=? WHERE id=?",
                params![e.to_string(), id],
            );
        }
        looked.map_err(|e| e.to_string())
    }
    fn look(&self, id: i64) -> Result<Vec<i64>> {
        let mut source = self.db().query_row(
            "SELECT feed_url, at_home, etag, modified FROM podcasts WHERE id=?",
            [id],
            |r| {
                Ok(Source {
                    feed_url: r.get(0)?,
                    at_home: r.get(1)?,
                    etag: r.get(2)?,
                    modified: r.get(3)?,
                })
            },
        )?;
        let got = fetch::feed(
            &source.feed_url,
            source.home().as_deref(),
            &source.etag,
            &source.modified,
        )?;
        if got.same {
            self.db().execute(
                "UPDATE podcasts SET checked_at=unixepoch(), error='' WHERE id=?",
                [id],
            )?;
            return Ok(Vec::new());
        }
        let feed::Read::Feed(mut parsed) = feed::read(&got.body, &got.content_type, &got.url)?
        else {
            bail!("The podcast's address leads to a web page now.")
        };
        source.etag = got.etag;
        source.modified = got.modified;
        if fetch::web(&parsed.moved).is_some()
            && parsed.moved != source.feed_url
            && let Ok((there, new)) = ask(&parsed.moved, false)
            && self
                .db()
                .query_row(
                    "SELECT 1 FROM podcasts WHERE feed_url=? AND id<>?",
                    params![there.feed_url, id],
                    |_| Ok(()),
                )
                .optional()?
                .is_none()
        {
            source = there;
            *parsed = new;
        }
        let mut db = self.db();
        let (_, arrived) = store(&mut db, &source, Some(id), &parsed)?;
        let followed: bool = db.query_row(
            "SELECT followed_at IS NOT NULL FROM podcasts WHERE id=?",
            [id],
            |r| r.get(0),
        )?;
        if !followed {
            return Ok(Vec::new());
        }
        for id in &arrived {
            db.execute("UPDATE podcast_episodes SET fresh=1 WHERE id=?", [id])?;
        }
        Ok(arrived)
    }

    /// The shows you follow whose feeds nobody has looked at for `seconds`.
    pub fn podcasts_due(&self, seconds: i64) -> Result<Vec<i64>, String> {
        self.many(
            "SELECT id FROM podcasts WHERE followed_at IS NOT NULL AND checked_at<=?
             ORDER BY checked_at",
            [now() - seconds],
            |r| r.get(0),
        )
    }

    /// Let go of shows you only looked at, a month on. Nothing you started,
    /// marked, kept, queued or saved goes with them.
    pub fn podcasts_tidy(&self) -> Result<usize, String> {
        let mut db = self.db();
        let mut run = || -> Result<usize> {
            let tx = db.transaction()?;
            let old: Vec<i64> = tx
                .prepare(
                    "SELECT p.id FROM podcasts p WHERE p.followed_at IS NULL AND p.opened_at<?
                     AND NOT EXISTS(SELECT 1 FROM podcast_episodes e WHERE e.podcast_id=p.id AND (
                        e.position>0 OR e.file<>''
                        OR EXISTS(SELECT 1 FROM podcast_marks m WHERE m.episode_id=e.id)
                        OR EXISTS(SELECT 1 FROM podcast_queue q WHERE q.episode_id=e.id)
                        OR EXISTS(SELECT 1 FROM saved s WHERE s.item_id='podcast:'||e.id)))",
                )?
                .query_map([now() - 30 * DAY], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in &old {
                tx.execute(
                    "DELETE FROM podcast_transcripts WHERE episode_id IN
                        (SELECT id FROM podcast_episodes WHERE podcast_id=?)",
                    [id],
                )?;
                tx.execute("DELETE FROM podcast_episodes WHERE podcast_id=?", [id])?;
                tx.execute("DELETE FROM podcasts WHERE id=?", [id])?;
            }
            tx.commit()?;
            Ok(old.len())
        };
        run().map_err(|e| e.to_string())
    }

    // ── episodes ────────────────────────────────────────────────────────────

    pub fn episode(&self, id: i64) -> Result<Episode, String> {
        let found = self.many(&format!("{EPISODE} WHERE e.id=?"), [id], episode)?;
        found
            .into_iter()
            .next()
            .ok_or_else(|| "That episode isn't in Tubcal any more.".into())
    }

    /// An episode by its show and the name its feed gives it.
    pub fn episode_by_guid(&self, podcast: i64, guid: &str) -> Result<Option<i64>, String> {
        let found = self.many(
            "SELECT id FROM podcast_episodes WHERE podcast_id=? AND guid=?",
            params![podcast, guid],
            |r| r.get(0),
        )?;
        Ok(found.into_iter().next())
    }

    /// The notes as the feed wrote them (HTML), and the address they're
    /// relative to.
    /// What finds an episode again anywhere: its feed, and its id in it.
    pub fn episode_ref(&self, id: i64) -> Result<(String, String), String> {
        let found = self.many(
            "SELECT p.feed_url, e.guid FROM podcast_episodes e
             JOIN podcasts p ON p.id=e.podcast_id WHERE e.id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        found
            .into_iter()
            .next()
            .ok_or_else(|| "This episode isn't here any more.".into())
    }

    pub fn episode_notes(&self, id: i64) -> Result<(String, String), String> {
        let found = self.many(
            "SELECT e.notes, CASE WHEN e.link='' THEN p.site ELSE e.link END
             FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id WHERE e.id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(found.into_iter().next().unwrap_or_default())
    }

    /// A part of a show's episodes, and how many match in all.
    pub fn podcast_episodes(
        &self,
        podcast: i64,
        wanted: &Wanted,
        from: usize,
        count: usize,
    ) -> Result<(Vec<Episode>, usize), String> {
        let words = wanted.words.trim();
        let like = format!(
            "%{}%",
            words
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let filter = "e.podcast_id=?1 AND (?2=0 OR e.heard_at=0)
            AND (?3='%%' OR e.title LIKE ?3 ESCAPE '\\' OR e.notes LIKE ?3 ESCAPE '\\')";
        let total: Vec<i64> = self.many(
            &format!("SELECT count(*) FROM podcast_episodes e WHERE {filter}"),
            params![podcast, wanted.unheard, like],
            |r| r.get(0),
        )?;
        let order = if wanted.oldest_first { "ASC" } else { "DESC" };
        let sql = format!(
            "{EPISODE} WHERE {filter} ORDER BY e.published_at {order}, e.id {order} LIMIT ?4 OFFSET ?5"
        );
        let args = params![podcast, wanted.unheard, like, count as i64, from as i64];
        Ok((self.many(&sql, args, episode)?, total[0] as usize))
    }

    /// New episodes of the shows you follow, newest first.
    pub fn episodes_new(&self) -> Result<Vec<Episode>, String> {
        let sql = format!(
            "{EPISODE} WHERE e.fresh=1 AND p.followed_at IS NOT NULL
             ORDER BY e.published_at DESC, e.id DESC LIMIT 400"
        );
        self.many(&sql, [], episode)
    }

    /// The episodes that speak of something, the best fit first, each with the
    /// words it was found by: its notes, your marks, a transcript kept here.
    pub fn episodes_about(&self, ask: &[String], since: i64, most: usize) -> Result<Vec<(Episode, String)>, String> {
        use tubcal_core::ask::fit;
        let rows = self.many(
            "SELECT e.id, p.title, e.title, e.notes, coalesce(t.lines,''),
                (SELECT coalesce(group_concat(m.note || ' ' || m.said, ' '),'') FROM podcast_marks m WHERE m.episode_id=e.id)
             FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id
             LEFT JOIN podcast_transcripts t ON t.episode_id=e.id
             WHERE (p.followed_at IS NOT NULL OR e.played_at>0) AND e.published_at>=?
             ORDER BY e.published_at DESC LIMIT 5000",
            [since],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?)),
        )?;
        let mut hits: Vec<(f32, i64, String)> = Vec::new();
        for (id, show, title, notes, lines, marks) in rows {
            let score = fit(ask, &title, &show, &format!("{marks} {notes} {lines}"));
            if score > 0.0 {
                let said = words::transcript_load(&lines).iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
                hits.push((score, id, format!("{marks} {} {said}", plain(&notes))));
            }
        }
        // the newest came first, and stays before an older one that fits as well
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        hits.truncate(most);
        hits.into_iter().map(|(_, id, text)| Ok((self.episode(id)?, text))).collect()
    }

    /// A transcript kept here already, as text.
    pub fn transcript_kept(&self, id: i64) -> Result<Option<String>, String> {
        let stored = self.many("SELECT lines FROM podcast_transcripts WHERE episode_id=?", [id], |r| r.get::<_, String>(0))?;
        Ok(stored.first().map(|t| {
            let mut out = String::new();
            for l in words::transcript_load(t) {
                if !l.who.is_empty() {
                    out.push_str(&format!("\n{}: ", l.who));
                }
                out.push_str(l.text.trim());
                out.push(' ');
            }
            out.trim().to_string()
        }))
    }

    /// The ones you're part way through, last heard first.
    pub fn episodes_started(&self) -> Result<Vec<Episode>, String> {
        let sql =
            format!("{EPISODE} WHERE e.position>0 ORDER BY e.played_at DESC, e.id DESC LIMIT 60");
        self.many(&sql, [], episode)
    }

    /// The ones kept on this computer, newest kept first.
    pub fn episodes_kept(&self) -> Result<Vec<Episode>, String> {
        let sql = format!("{EPISODE} WHERE e.file<>'' ORDER BY e.kept_at DESC, e.id DESC");
        self.many(&sql, [], episode)
    }

    /// The next episode of the same show that you haven't heard.
    pub fn episode_after(&self, id: i64) -> Result<Option<i64>, String> {
        let found = self.many(
            "SELECT e.id FROM podcast_episodes e JOIN podcast_episodes c ON c.id=?
             WHERE e.podcast_id=c.podcast_id AND e.heard_at=0 AND e.kind<>'trailer'
                AND (e.published_at,e.id)>(c.published_at,c.id)
             ORDER BY e.published_at, e.id LIMIT 1",
            [id],
            |r| r.get(0),
        )?;
        Ok(found.into_iter().next())
    }

    /// Where you are in an episode. A private session keeps nothing.
    pub fn episode_progress(&self, id: i64, position: f64, duration: f64) -> Result<(), String> {
        if !(position.is_finite() && duration.is_finite() && position >= 0.) {
            return Err("Invalid playback time.".into());
        }
        let db = self.db();
        if self.private() {
            return Ok(());
        }
        db.execute(
            "UPDATE podcast_episodes SET position=?2, played_at=unixepoch(), fresh=0,
                duration=CASE WHEN ?3>0 THEN ?3 ELSE duration END WHERE id=?1",
            params![id, position, duration],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }

    /// An episode you listened to until its end.
    pub fn episode_finished(&self, id: i64) -> Result<(), String> {
        if self.private() {
            return Ok(());
        }
        self.episodes_heard(&[id], true)
    }

    /// Mark episodes heard, or not heard.
    pub fn episodes_heard(&self, ids: &[i64], heard: bool) -> Result<(), String> {
        let mut db = self.db();
        let mut run = || -> rusqlite::Result<()> {
            let tx = db.transaction()?;
            for id in ids {
                tx.execute(
                    "UPDATE podcast_episodes SET position=0, fresh=0,
                        heard_at=CASE WHEN ?2 THEN unixepoch() ELSE 0 END WHERE id=?1",
                    params![id, heard],
                )?;
                if heard {
                    tx.execute("DELETE FROM podcast_queue WHERE episode_id=?", [id])?;
                }
            }
            tx.commit()
        };
        run().map_err(|e| e.to_string())
    }

    /// Take episodes out of what's new, or put them back.
    pub fn episodes_fresh(&self, ids: &[i64], fresh: bool) -> Result<(), String> {
        let mut db = self.db();
        let mut run = || -> rusqlite::Result<()> {
            let tx = db.transaction()?;
            for id in ids {
                tx.execute(
                    "UPDATE podcast_episodes SET fresh=? WHERE id=?",
                    params![fresh, id],
                )?;
            }
            tx.commit()
        };
        run().map_err(|e| e.to_string())
    }

    /// Forget where you stopped and what you've heard, everywhere.
    pub fn podcasts_forget(&self) -> Result<usize, String> {
        self.change(
            "UPDATE podcast_episodes SET position=0, played_at=0, heard_at=0
             WHERE position>0 OR played_at>0 OR heard_at>0",
            [],
        )
    }

    // ── what's next ─────────────────────────────────────────────────────────

    pub fn podcast_queue(&self) -> Result<Vec<Episode>, String> {
        let sql = format!(
            "{EPISODE} JOIN podcast_queue n ON n.episode_id=e.id ORDER BY n.place, n.rowid"
        );
        self.many(&sql, [], episode)
    }

    /// The whole queue, in this order.
    pub fn podcast_queue_set(&self, ids: &[i64]) -> Result<(), String> {
        let mut db = self.db();
        let mut run = || -> rusqlite::Result<()> {
            let tx = db.transaction()?;
            tx.execute("DELETE FROM podcast_queue", [])?;
            for (place, id) in ids.iter().enumerate() {
                tx.execute(
                    "INSERT OR IGNORE INTO podcast_queue(episode_id,place)
                     SELECT id, ? FROM podcast_episodes WHERE id=?",
                    params![place as i64, id],
                )?;
            }
            tx.commit()
        };
        run().map_err(|e| e.to_string())
    }

    // ── marked moments ──────────────────────────────────────────────────────

    /// Every moment you marked, newest first; or one episode's, in order.
    pub fn podcast_marks(&self, episode: Option<i64>) -> Result<Vec<Mark>, String> {
        match episode {
            Some(id) => self.many(
                &format!("{MARK} WHERE m.episode_id=? ORDER BY m.at, m.id"),
                [id],
                mark,
            ),
            None => self.many(
                &format!("{MARK} ORDER BY m.made_at DESC, m.id DESC"),
                [],
                mark,
            ),
        }
    }

    pub fn podcast_mark(&self, episode: i64, at: f64, said: &str) -> Result<i64, String> {
        if !(at.is_finite() && at >= 0.) {
            return Err("Invalid playback time.".into());
        }
        let said: String = said.chars().take(600).collect();
        let db = self.db();
        db.execute(
            "INSERT INTO podcast_marks(episode_id,at,said,made_at) VALUES(?,?,?,unixepoch())",
            params![episode, at, said],
        )
        .map_err(|e| e.to_string())?;
        Ok(db.last_insert_rowid())
    }

    pub fn podcast_mark_note(&self, id: i64, note: &str) -> Result<(), String> {
        let note: String = note.trim().chars().take(4000).collect();
        self.change(
            "UPDATE podcast_marks SET note=? WHERE id=?",
            params![note, id],
        )
        .map(|_| ())
    }

    /// What was being said there, once the transcript has been read.
    pub fn podcast_mark_said(&self, id: i64, said: &str) -> Result<(), String> {
        let said: String = said.chars().take(600).collect();
        self.change(
            "UPDATE podcast_marks SET said=? WHERE id=?",
            params![said, id],
        )
        .map(|_| ())
    }

    pub fn podcast_unmark(&self, id: i64) -> Result<(), String> {
        self.change("DELETE FROM podcast_marks WHERE id=?", [id])
            .map(|_| ())
    }

    /// Put back a mark that was taken away, as it was.
    pub fn podcast_remark(&self, m: &Mark) -> Result<(), String> {
        self.change(
            "INSERT OR IGNORE INTO podcast_marks(id,episode_id,at,note,said,made_at)
             VALUES(?,?,?,?,?,?)",
            params![m.id, m.episode_id, m.at, m.note, m.said, m.made_at],
        )
        .map(|_| ())
    }

    // ── beside the sound ────────────────────────────────────────────────────

    /// What of an episode lives on the web, and the host that may be at home.
    fn beside(&self, id: i64) -> Result<(String, String, String, String, Option<String>)> {
        Ok(self.db().query_row(
            "SELECT e.chapters_url, e.transcript_url, e.transcript_type, e.audio_url,
                    CASE WHEN p.at_home THEN p.feed_url ELSE '' END
             FROM podcast_episodes e JOIN podcasts p ON p.id=e.podcast_id WHERE e.id=?",
            [id],
            |r| {
                let home: String = r.get(4)?;
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    fetch::host(&home),
                ))
            },
        )?)
    }

    /// An episode's chapters: the feed's own, the file it names, or the times
    /// written in the notes. Empty when it has none.
    pub fn episode_chapters(&self, id: i64) -> Result<Vec<Chapter>, String> {
        self.chapters(id).map_err(|e| e.to_string())
    }
    fn chapters(&self, id: i64) -> Result<Vec<Chapter>> {
        let (stored, notes): (String, String) = self.db().query_row(
            "SELECT chapters, notes FROM podcast_episodes WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if !stored.is_empty() {
            return Ok(words::chapters_load(&stored));
        }
        let (url, _, _, _, home) = self.beside(id)?;
        let mut list = Vec::new();
        if !url.is_empty() {
            match fetch::small(&url, home.as_deref(), 4 * 1024 * 1024) {
                Ok((_, body)) => list = words::chapters_json(&body),
                // try the file again another time
                Err(_) => return Ok(words::chapters_in_notes(&notes)),
            }
        }
        if list.is_empty() {
            list = words::chapters_in_notes(&notes);
        }
        self.db().execute(
            "UPDATE podcast_episodes SET chapters=? WHERE id=?",
            params![words::chapters_store(&list), id],
        )?;
        Ok(list)
    }

    /// An episode's transcript, asked for once and then kept. Empty when the
    /// show doesn't publish one.
    pub fn episode_transcript(&self, id: i64) -> Result<Vec<Line>, String> {
        self.transcript(id).map_err(|e| e.to_string())
    }
    fn transcript(&self, id: i64) -> Result<Vec<Line>> {
        let stored: Option<String> = self
            .db()
            .query_row(
                "SELECT lines FROM podcast_transcripts WHERE episode_id=?",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(text) = stored {
            return Ok(words::transcript_load(&text));
        }
        let (_, url, kind, _, home) = self.beside(id)?;
        if url.is_empty() {
            return Ok(Vec::new());
        }
        let (served, body) = fetch::small(&url, home.as_deref(), 16 * 1024 * 1024)?;
        let kind = if kind.is_empty() { served } else { kind };
        let lines = words::transcript(&kind, &body);
        ensure!(
            !lines.is_empty(),
            "The transcript has no words Tubcal can read."
        );
        self.db().execute(
            "INSERT OR REPLACE INTO podcast_transcripts(episode_id,lines)
             SELECT id, ? FROM podcast_episodes WHERE id=?",
            params![words::transcript_store(&lines), id],
        )?;
        Ok(lines)
    }

    /// Where the player finds an episode: the copy on this computer, or an
    /// address on this computer that passes the host's audio on.
    pub fn episode_audio(&self, id: i64) -> Result<String, String> {
        if let Some(file) = self.kept_file(id).filter(|f| f.is_file()) {
            return Ok(file.to_string_lossy().into_owned());
        }
        let run = || {
            let (_, _, _, url, home) = self.beside(id)?;
            self.media().add(Arc::new(Track::new(&url, home)), "audio")
        };
        run().map_err(|e: anyhow::Error| e.to_string())
    }

    /// Why an episode won't play: asks its host for the first bytes.
    pub fn episode_trouble(&self, id: i64) -> String {
        let run = || -> Result<()> {
            let (_, _, _, url, home) = self.beside(id)?;
            fetch::audio(&url, home.as_deref(), "bytes=0-1").map(|_| ())
        };
        match run() {
            Ok(()) => "Tubcal can't play this file.".into(),
            Err(e) => e.to_string(),
        }
    }

    // ── finding shows ───────────────────────────────────────────────────────

    pub fn directory_search(&self, words: &str, country: &str) -> Result<Vec<Found>, String> {
        directory::search(words, country).map_err(|e| e.to_string())
    }
    pub fn directory_episodes(
        &self,
        words: &str,
        country: &str,
    ) -> Result<Vec<FoundEpisode>, String> {
        directory::search_episodes(words, country).map_err(|e| e.to_string())
    }
    /// The most listened to; the answer is remembered for a few hours.
    pub fn directory_top(&self, country: &str, genre: i64) -> Result<Vec<Found>, String> {
        type Charts = HashMap<(String, i64), (Instant, Vec<Found>)>;
        static CHARTS: std::sync::LazyLock<Mutex<Charts>> =
            std::sync::LazyLock::new(Default::default);
        let key = (country.to_owned(), genre);
        if let Some((at, list)) = CHARTS.lock().unwrap().get(&key)
            && at.elapsed() < Duration::from_secs(4 * 3600)
        {
            return Ok(list.clone());
        }
        let list = directory::top(country, genre).map_err(|e| e.to_string())?;
        if !list.is_empty() {
            let mut charts = CHARTS.lock().unwrap();
            charts.insert(key, (Instant::now(), list.clone()));
        }
        Ok(list)
    }

    // ── carrying shows elsewhere ────────────────────────────────────────────

    /// The shows you follow as an OPML file, which other podcast apps read.
    pub fn podcasts_opml(&self) -> Result<String, String> {
        let esc = html_escape::encode_double_quoted_attribute::<str>;
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head><title>Podcasts from Tubcal</title></head>\n  <body>\n",
        );
        for s in self.podcasts()? {
            out.push_str(&format!(
                "    <outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\" htmlUrl=\"{2}\"/>\n",
                esc(&s.title),
                esc(&s.feed_url),
                esc(&s.site)
            ));
        }
        out.push_str("  </body>\n</opml>\n");
        Ok(out)
    }
}

/// The feeds an OPML file lists.
pub fn opml_feeds(text: &str) -> Vec<String> {
    let mut reader = quick_xml::Reader::from_str(text);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    let mut out: Vec<String> = Vec::new();
    use quick_xml::events::Event;
    while let Ok(event) = reader.read_event() {
        let e = match &event {
            Event::Start(e) | Event::Empty(e) => e,
            Event::Eof => break,
            _ => continue,
        };
        let found = e
            .attributes()
            .with_checks(false)
            .flatten()
            .find(|a| a.key.as_ref().eq_ignore_ascii_case("xmlurl"))
            .and_then(|a| fetch::web(&html_escape::decode_html_entities(&a.value)));
        if let Some(u) = found
            && !out.iter().any(|x| x == u.as_str())
        {
            out.push(u.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests;

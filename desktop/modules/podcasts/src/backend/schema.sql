-- Podcasts. A show is here once you've opened it; `followed_at` says you
-- follow it. NULL in speed, trim_silence and even_voice means "as usual".
CREATE TABLE IF NOT EXISTS podcasts (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  feed_url     TEXT NOT NULL UNIQUE,
  at_home      INTEGER NOT NULL DEFAULT 0,
  title        TEXT NOT NULL,
  author       TEXT NOT NULL DEFAULT '',
  image        TEXT NOT NULL DEFAULT '',
  site         TEXT NOT NULL DEFAULT '',
  language     TEXT NOT NULL DEFAULT '',
  serial       INTEGER NOT NULL DEFAULT 0,
  explicit     INTEGER NOT NULL DEFAULT 0,
  etag         TEXT NOT NULL DEFAULT '',
  modified     TEXT NOT NULL DEFAULT '',
  checked_at   INTEGER NOT NULL DEFAULT 0,
  error        TEXT NOT NULL DEFAULT '',
  followed_at  INTEGER,
  opened_at    INTEGER NOT NULL DEFAULT 0,
  speed        REAL,
  trim_silence INTEGER,
  even_voice   INTEGER,
  skip_start   REAL NOT NULL DEFAULT 0,
  skip_end     REAL NOT NULL DEFAULT 0,
  keep_newest  INTEGER NOT NULL DEFAULT 0,
  oldest_first INTEGER NOT NULL DEFAULT 0,
  about        TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS podcast_episodes (
  id              INTEGER PRIMARY KEY AUTOINCREMENT,
  podcast_id      INTEGER NOT NULL REFERENCES podcasts(id),
  guid            TEXT NOT NULL,
  title           TEXT NOT NULL,
  audio_url       TEXT NOT NULL,
  audio_type      TEXT NOT NULL DEFAULT '',
  audio_bytes     INTEGER NOT NULL DEFAULT 0,
  link            TEXT NOT NULL DEFAULT '',
  image           TEXT NOT NULL DEFAULT '',
  published_at    INTEGER NOT NULL DEFAULT 0,
  duration        REAL NOT NULL DEFAULT 0,
  season          INTEGER NOT NULL DEFAULT 0,
  number          INTEGER NOT NULL DEFAULT 0,
  kind            TEXT NOT NULL DEFAULT 'full',
  position        REAL NOT NULL DEFAULT 0,
  played_at       INTEGER NOT NULL DEFAULT 0,
  heard_at        INTEGER NOT NULL DEFAULT 0,
  fresh           INTEGER NOT NULL DEFAULT 0,
  file            TEXT NOT NULL DEFAULT '',
  file_bytes      INTEGER NOT NULL DEFAULT 0,
  kept_at         INTEGER NOT NULL DEFAULT 0,
  kept_by_show    INTEGER NOT NULL DEFAULT 0,
  transcript_url  TEXT NOT NULL DEFAULT '',
  transcript_type TEXT NOT NULL DEFAULT '',
  chapters_url    TEXT NOT NULL DEFAULT '',
  chapters        TEXT NOT NULL DEFAULT '',
  notes           TEXT NOT NULL DEFAULT '',
  UNIQUE (podcast_id, guid)
);
CREATE INDEX IF NOT EXISTS podcast_episodes_by_date
  ON podcast_episodes(podcast_id, published_at);

CREATE TABLE IF NOT EXISTS podcast_transcripts (
  episode_id INTEGER PRIMARY KEY REFERENCES podcast_episodes(id),
  lines      TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS podcast_marks (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  episode_id INTEGER NOT NULL REFERENCES podcast_episodes(id),
  at         REAL NOT NULL,
  note       TEXT NOT NULL DEFAULT '',
  said       TEXT NOT NULL DEFAULT '',
  made_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS podcast_marks_by_episode ON podcast_marks(episode_id, at);

CREATE TABLE IF NOT EXISTS podcast_queue (
  episode_id INTEGER PRIMARY KEY REFERENCES podcast_episodes(id),
  place      INTEGER NOT NULL
);

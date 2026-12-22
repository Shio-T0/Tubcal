CREATE TABLE IF NOT EXISTS settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS history (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  platform    TEXT NOT NULL,
  item_id     TEXT NOT NULL UNIQUE,
  title       TEXT,
  source_id   TEXT,
  source_name TEXT,
  thumbnail   TEXT,
  url         TEXT,
  watch_count INTEGER NOT NULL DEFAULT 1,
  position    REAL NOT NULL DEFAULT 0,
  duration    REAL NOT NULL DEFAULT 0,
  watched_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS saved (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  platform  TEXT NOT NULL,
  item_id   TEXT NOT NULL UNIQUE,
  payload   TEXT NOT NULL,
  saved_at  INTEGER NOT NULL
);

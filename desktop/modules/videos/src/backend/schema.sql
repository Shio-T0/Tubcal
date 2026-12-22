CREATE TABLE IF NOT EXISTS subscriptions (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  platform     TEXT NOT NULL CHECK (platform = 'youtube'),
  source_id    TEXT NOT NULL,
  display_name TEXT NOT NULL,
  thumbnail    TEXT,
  added_at     INTEGER NOT NULL,
  UNIQUE (platform, source_id)
);

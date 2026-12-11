import json
import os
import sqlite3
import time

from . import config

SCHEMA = """
CREATE TABLE IF NOT EXISTS subscriptions (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  platform     TEXT NOT NULL CHECK (platform IN ('youtube','reddit','github')),
  source_id    TEXT NOT NULL,
  display_name TEXT NOT NULL,
  thumbnail    TEXT,
  added_at     INTEGER NOT NULL,
  UNIQUE (platform, source_id)
);

CREATE TABLE IF NOT EXISTS settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cache (
  key        TEXT PRIMARY KEY,
  payload    TEXT NOT NULL,
  fetched_at INTEGER NOT NULL,
  ttl        INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS oauth (
  provider      TEXT PRIMARY KEY,
  client_id     TEXT NOT NULL,
  client_secret TEXT NOT NULL,
  access_token  TEXT,
  refresh_token TEXT,
  expires_at    INTEGER,
  scopes        TEXT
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

-- The Archive (local "second brain"): transcribed + embedded watched videos.
CREATE TABLE IF NOT EXISTS brain_docs (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id     TEXT NOT NULL UNIQUE,             -- 'yt:VIDEO_ID'
  platform    TEXT NOT NULL DEFAULT 'youtube',
  title       TEXT,
  source_id   TEXT,
  source_name TEXT,
  thumbnail   TEXT,
  url         TEXT,
  duration    REAL,
  status      TEXT NOT NULL DEFAULT 'queued',   -- queued|transcribing|embedding|ready|error
  error       TEXT,
  lang        TEXT,
  transcript  TEXT,                             -- full plaintext (segments joined)
  summary     TEXT,                             -- LLM TL;DR (null until generated)
  added_at    INTEGER NOT NULL,
  indexed_at  INTEGER
);

CREATE TABLE IF NOT EXISTS brain_chunks (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  doc_id    INTEGER NOT NULL REFERENCES brain_docs(id) ON DELETE CASCADE,
  item_id   TEXT NOT NULL,
  idx       INTEGER NOT NULL,
  t_start   REAL NOT NULL,                      -- seconds into the video (deep-link target)
  t_end     REAL,
  text      TEXT NOT NULL,
  embedding BLOB                                -- packed float32 vector
);
CREATE INDEX IF NOT EXISTS idx_brain_chunks_doc ON brain_chunks(doc_id);

-- The Edition (No 00): embedded feed items + pre-built daily papers.
CREATE TABLE IF NOT EXISTS feed_vectors (
  item_id      TEXT PRIMARY KEY,                -- 'yt:ID' | 'rd:ID' | 'hn:ID'
  platform     TEXT NOT NULL,
  title        TEXT,
  snippet      TEXT,
  url          TEXT,
  source_id    TEXT,
  source_name  TEXT,
  thumbnail    TEXT,
  score        INTEGER,
  comments     INTEGER,
  published_at INTEGER,
  vector       BLOB,                            -- UNIT-normalized packed float32
  model        TEXT,                            -- embed model; mismatch => re-embed
  embedded_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_feed_vectors_time ON feed_vectors(published_at);

CREATE TABLE IF NOT EXISTS editor_state (
  key     TEXT PRIMARY KEY,                      -- 'session' | future keys
  value   TEXT NOT NULL,                         -- JSON payload
  updated INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS editions (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  date     TEXT NOT NULL UNIQUE,                -- 'YYYY-MM-DD' local
  status   TEXT NOT NULL,                       -- 'wire' | 'edited'
  model    TEXT,                                -- chat model used (null for wire)
  sources  INTEGER NOT NULL,                    -- item count that fed this paper
  build_ms INTEGER NOT NULL,
  payload  TEXT NOT NULL,                       -- the complete pre-rendered edition JSON
  built_at INTEGER NOT NULL
);
"""

DEFAULT_SETTINGS = {
    "theme": "dark",
    # Settings → Your data: how many daily snapshots of this file to keep
    # (server/snapshots.py); 0 stops the daily copy.
    "snapshots_keep": 7,
    # Fast mode (Settings → Appearance): nothing animates or transitions, anywhere.
    # Stamped on <html data-fast> at serve time so even the first paint is still.
    "fast_mode": False,
    # 3D objects (Settings → Appearance, and an installer option): the home screen
    # is a box you turn, the set on its front and a channel on each other side.
    "objects_3d": False,
    "reddit_sort": "hot",
    "hn_list": "top",
    "foryou_weights": {"youtube": 2, "reddit": 2, "hackernews": 1},
    # Player preferences.
    "solo_audio": True,   # only the focused video plays sound; others auto-mute
    "playback_rate": 1,   # remembered across videos
    "player_volume": 1,   # 0..1, remembered across videos (custom controls)
    # Desktop notify-send 10 min before a subscribed channel goes live.
    "notify_live": True,
    # [from_hour, to_hour] when live alerts keep quiet (server/notifier.py) and the
    # home screen offers to let the set sleep; null = no quiet hours.
    "quiet_hours": None,
    # The Archive (local second brain): transcription + semantic search + LLM.
    "brain_enabled": True,        # master gate for the background worker
    "brain_auto_index": False,    # opt-in: index videos as you watch them
    "brain_whisper_model": "base",        # faster-whisper size (tiny→medium)
    "brain_llm_model": "qwen3.5:9b",     # Ollama chat model for summaries/ask
    "brain_embed_model": "nomic-embed-text",  # Ollama embedding model
    # The Edition (No 00): the daily synthesized paper.
    "edition_enabled": True,      # master gate for the builder thread
    "edition_hour": 6,            # local hour after which today's paper is composed
    "edition_llm_model": "",      # chat model override (blank -> brain_llm_model)
    # The Anime room: AniList sync + local episode source.
    "anime_autosync": True,       # finishing an episode bumps AniList progress
    "anime_sub_pref": "sub",      # 'sub' | 'dub'
    "anime_source_url": "",       # aggregator base URL (blank → config/env default)
    "anime_provider": "",         # adapter-specific provider hint (optional)
    "anime_theme_audio": True,    # play a title's opening when its page opens
    "anime_theme_volume": 0.35,   # 0..1, the opening's volume
    "anime_theme_seconds": 30,    # how long it plays (0 = the whole song)
    "anime_auto_skip": False,     # the player jumps an episode's opening by itself
    # How subtitles look in every player (frontend/src/lib/subtitleStyle.js has the
    # same shape). `updated_at` lets the phone⇄desktop data sync keep the newer one.
    "subtitle_style": {
        "size": 1, "font": "sans", "weight": 600, "color": "#ffffff", "edge": "outline",
        "bg": 0, "bg_color": "#000000", "position": 6, "lang": "", "show": True,
        "updated_at": 0,
    },
    # The Composing Room (code editor): vim-driven CodeMirror over EDITOR_ROOT.
    "editor_autosave": False,     # write buffers on blur/idle instead of only :w
    "editor_leader": " ",         # vim <leader> key (space, like modern nvim rigs)
    "editor_lsp_enabled": True,   # attach language servers when their binary exists
    "editor_relative_lines": False,  # relative line numbers (hybrid: current abs)
    # Room configuration.
    "active_rooms": ["edition", "youtube", "reddit", "hackernews", "archive", "editor", "dev"],
    "max_active_rooms": 8,
}


_prepared = set()  # DB paths whose dir exists and whose file is already in WAL


def connect():
    path = config.DB_PATH
    first = path not in _prepared
    if first:
        # The folder is this user's alone: it holds account tokens, what you watched
        # and the Archive's audio, and SQLite's -wal/-shm files are made with the
        # umask's permissions before init_db narrows the database's own.
        config.DATA_DIR.mkdir(mode=0o700, parents=True, exist_ok=True)
        try:
            if config.DATA_DIR.stat().st_mode & 0o077:
                os.chmod(config.DATA_DIR, 0o700)
        except OSError:
            pass
    con = sqlite3.connect(path, timeout=10)
    con.row_factory = sqlite3.Row
    # journal_mode is persisted in the file, so it is set once per path rather than
    # on every connection (it takes a lock to check); the rest are per-connection
    # tuning. synchronous=NORMAL is safe (durable) under WAL and much faster on
    # writes; mmap reads avoid syscalls; a 16 MB page cache and in-memory temp
    # tables cut per-request latency for this local, single-user workload.
    if first:
        con.execute("PRAGMA journal_mode=WAL")
        _prepared.add(path)
    con.execute("PRAGMA synchronous=NORMAL")
    con.execute("PRAGMA mmap_size=268435456")   # 256 MB
    con.execute("PRAGMA cache_size=-16000")      # 16 MB (negative = KiB)
    con.execute("PRAGMA temp_store=MEMORY")
    return con


def _check_db_writable():
    """Verify the database file and its directory are writable. Logs a clear
    error if not, so permission/disk-space issues surface at startup instead
    of on the first save."""
    try:
        db_path = config.DB_PATH
        # Ensure parent directory exists and is writable.
        db_path.parent.mkdir(parents=True, exist_ok=True)
        if not db_path.parent.is_dir():
            raise OSError(f"Data directory does not exist or is not a directory: {db_path.parent}")
        # Touch the DB file if missing, then do a test write.
        con = sqlite3.connect(str(db_path), timeout=5)
        con.execute("CREATE TABLE IF NOT EXISTS _writability_check (id INTEGER PRIMARY KEY)")
        con.execute("INSERT INTO _writability_check (id) VALUES (1)")
        con.execute("DELETE FROM _writability_check")
        con.commit()
        con.close()
    except Exception as e:
        import logging
        logging.getLogger("tubcal").error(
            "tubcal.db is not writable at %s — check permissions/disk space: %s",
            config.DB_PATH, e,
        )


def init_db():
    _check_db_writable()
    con = connect()
    with con:
        con.executescript(SCHEMA)
        # Migrate older DBs that predate the resume-position columns.
        for col, decl in (("position", "REAL NOT NULL DEFAULT 0"),
                          ("duration", "REAL NOT NULL DEFAULT 0")):
            try:
                con.execute(f"ALTER TABLE history ADD COLUMN {col} {decl}")
            except sqlite3.OperationalError:
                pass  # column already exists
        # Migration: update subscriptions CHECK constraint to include 'github'.
        # SQLite can't ALTER a CHECK, so we recreate the table if the old
        # constraint is still in place (i.e. 'github' would be rejected).
        try:
            con.execute("INSERT INTO subscriptions (platform, source_id, display_name, added_at) "
                        "VALUES ('github', '_migration_test', '_', 0)")
            con.execute("DELETE FROM subscriptions WHERE platform='github' AND source_id='_migration_test'")
        except sqlite3.IntegrityError:
            # Old CHECK constraint — recreate the table with the updated constraint.
            con.executescript("""
                CREATE TABLE subscriptions_new (
                  id           INTEGER PRIMARY KEY AUTOINCREMENT,
                  platform     TEXT NOT NULL CHECK (platform IN ('youtube','reddit','github')),
                  source_id    TEXT NOT NULL,
                  display_name TEXT NOT NULL,
                  thumbnail    TEXT,
                  added_at     INTEGER NOT NULL,
                  UNIQUE (platform, source_id)
                );
                INSERT INTO subscriptions_new SELECT * FROM subscriptions;
                DROP TABLE subscriptions;
                ALTER TABLE subscriptions_new RENAME TO subscriptions;
            """)
        # A brand-new database starts with no modules seen, so note_modules
        # switches on every room this install chose (GitHub included).
        if con.execute("SELECT COUNT(*) FROM settings").fetchone()[0] == 0:
            con.execute("INSERT INTO settings (key, value) VALUES ('_modules_seen', '[]')")
        for key, value in DEFAULT_SETTINGS.items():
            con.execute(
                "INSERT OR IGNORE INTO settings (key, value) VALUES (?, ?)",
                (key, json.dumps(value)),
            )
        # Migration: existing DBs seeded before The Composing Room have
        # active_rooms without 'editor' and max_active_rooms stuck at 7,
        # which would reject enabling the room. One-time bump for both.
        row = con.execute("SELECT value FROM settings WHERE key='active_rooms'").fetchone()
        if row:
            rooms = json.loads(row["value"])
            if "editor" not in rooms:
                rooms.append("editor")
                con.execute("UPDATE settings SET value=? WHERE key='active_rooms'",
                            (json.dumps(rooms),))
                mx = con.execute("SELECT value FROM settings WHERE key='max_active_rooms'").fetchone()
                if mx and json.loads(mx["value"]) < len(rooms):
                    con.execute("UPDATE settings SET value=? WHERE key='max_active_rooms'",
                                (json.dumps(len(rooms)),))
            # Migration: the Front Page was retired and The Anime became its own
            # section, so neither is a room any more. Drop any id the registry no
            # longer knows — left in, it would count against max_active_rooms and
            # make saving the rooms setting fail validation.
            known = [r for r in rooms if r in config.ROOM_IDS]
            if known != rooms:
                con.execute("UPDATE settings SET value=? WHERE key='active_rooms'",
                            (json.dumps(known),))
    con.close()
    _ensure_incremental_vacuum()
    try:
        os.chmod(config.DB_PATH, 0o600)
    except OSError:
        pass
    prune_old_data()


def _ensure_incremental_vacuum():
    """One-time: put the DB in INCREMENTAL auto_vacuum mode and reclaim free pages.

    auto_vacuum can only be changed by a full VACUUM, so this rewrites the file
    once (reclaiming pages left by prior deletes) and is a cheap no-op on every
    later startup once the mode is already INCREMENTAL. Thereafter prune_old_data
    reclaims space cheaply via `PRAGMA incremental_vacuum`."""
    con = sqlite3.connect(config.DB_PATH, timeout=30, isolation_level=None)
    try:
        mode = con.execute("PRAGMA auto_vacuum").fetchone()[0]
        if mode != 2:  # 2 == INCREMENTAL
            con.execute("PRAGMA auto_vacuum=INCREMENTAL")
            con.execute("VACUUM")
    except sqlite3.OperationalError:
        pass
    finally:
        con.close()


def prune_old_data(history_cap=2000, cache_max_age=7 * 86400):
    """Keep tubcal.db lean: cap watch history and drop long-dead cache rows
    (kept past their TTL only for stale-while-error; a week old is useless)."""
    con = connect()
    try:
        with con:
            con.execute(
                "DELETE FROM history WHERE id NOT IN "
                "(SELECT id FROM history ORDER BY watched_at DESC LIMIT ?)",
                (history_cap,),
            )
            con.execute(
                "DELETE FROM cache WHERE fetched_at < ?",
                (int(time.time()) - cache_max_age,),
            )
    except sqlite3.OperationalError:
        pass  # cache table may not exist on a very first run
    con.close()
    try:
        feed_vectors_prune()
        edition_prune()
    except sqlite3.OperationalError:
        pass  # tables may not exist on a very first run
    # Hand freed pages back to the filesystem (cheap under INCREMENTAL auto_vacuum;
    # no-op otherwise). Runs outside any transaction on an autocommit connection.
    try:
        vac = sqlite3.connect(config.DB_PATH, timeout=30, isolation_level=None)
        vac.execute("PRAGMA incremental_vacuum")
        vac.close()
    except sqlite3.OperationalError:
        pass


# ---- settings ----

def note_modules(installed, chosen=False):
    """Switch on (Settings → Rooms) the room of a module that's new since the last
    start: you added it with `tubcal add`. On a brand-new database, every room
    the installer was told to install (`chosen`: TUBCAL_MODULES is set) starts
    on, GitHub included; without that choice the defaults stand. An existing
    database meeting this for the first time only records what's there, so the
    rooms you had switched off stay off. A removed module's room keeps its place
    in active_rooms; the page hides what isn't installed."""
    if not installed:
        return []
    seen = get_setting("_modules_seen")
    if seen == [] and not chosen:
        seen = None  # a new database without an installer's choice: the defaults
    added = [] if seen is None else [m for m in installed if m not in seen and m in config.ROOM_IDS]
    if added:
        rooms = get_setting("active_rooms") or []
        rooms += [m for m in added if m not in rooms]
        set_setting("active_rooms", rooms)
        if (get_setting("max_active_rooms") or 0) < len(rooms):
            set_setting("max_active_rooms", len(rooms))
    if seen is None or sorted(seen) != sorted(installed):
        set_setting("_modules_seen", list(installed))
    return added


def note_install(choices):
    """Apply what the installer was told this time (install.conf, exported by the
    launcher), when it differs from what it was told last time. So re-running
    install.sh with a new choice changes the setting, while a switch you flipped
    in Settings stays flipped across restarts. `choices` maps a setting key to the
    installer's value, or None where the installer said nothing."""
    seen = get_setting("_install_seen") or {}
    applied = {}
    for key, value in choices.items():
        if value is None or seen.get(key) == value:
            continue
        set_setting(key, value)
        applied[key] = value
    if applied:
        set_setting("_install_seen", {**seen, **applied})
    return applied


# Settings that hold a credential (an older GitHub link kept its token here): read
# with get_setting by the code that uses them, never handed to the page.
SECRET_SETTINGS = {"github_token"}


def get_settings():
    con = connect()
    rows = con.execute("SELECT key, value FROM settings").fetchall()
    con.close()
    return {r["key"]: json.loads(r["value"]) for r in rows
            if not r["key"].startswith("_") and r["key"] not in SECRET_SETTINGS}


def get_setting(key, default=None):
    con = connect()
    row = con.execute("SELECT value FROM settings WHERE key=?", (key,)).fetchone()
    con.close()
    return json.loads(row["value"]) if row else default


def set_setting(key, value):
    con = connect()
    with con:
        con.execute(
            "INSERT INTO settings (key, value) VALUES (?, ?) "
            "ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            (key, json.dumps(value)),
        )
    con.close()


def delete_setting(key):
    con = connect()
    with con:
        con.execute("DELETE FROM settings WHERE key=?", (key,))
    con.close()


# ---- editor (The Composing Room) ----
# Session blobs (open tabs, cursor positions, pane layout) live in their own
# tiny KV table so they don't pollute the user-facing settings payload.

def editor_state_get(key, default=None):
    con = connect()
    row = con.execute("SELECT value FROM editor_state WHERE key=?", (key,)).fetchone()
    con.close()
    return json.loads(row["value"]) if row else default


def editor_state_set(key, value):
    con = connect()
    with con:
        con.execute(
            "INSERT INTO editor_state (key, value, updated) VALUES (?, ?, ?) "
            "ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated=excluded.updated",
            (key, json.dumps(value), int(time.time())),
        )
    con.close()


# ---- subscriptions ----

def list_subscriptions(platform=None):
    con = connect()
    if platform:
        rows = con.execute(
            "SELECT * FROM subscriptions WHERE platform=? ORDER BY display_name COLLATE NOCASE",
            (platform,),
        ).fetchall()
    else:
        rows = con.execute(
            "SELECT * FROM subscriptions ORDER BY platform, display_name COLLATE NOCASE"
        ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def add_subscription(platform, source_id, display_name, thumbnail):
    con = connect()
    try:
        with con:
            cur = con.execute(
                "INSERT INTO subscriptions (platform, source_id, display_name, thumbnail, added_at) "
                "VALUES (?, ?, ?, ?, ?)",
                (platform, source_id, display_name, thumbnail, int(time.time())),
            )
            rid = cur.lastrowid
    except sqlite3.IntegrityError:
        con.close()
        return None
    row = con.execute("SELECT * FROM subscriptions WHERE id=?", (rid,)).fetchone()
    con.close()
    return dict(row)


def set_subscription_thumbnail(sub_id, thumbnail):
    con = connect()
    with con:
        con.execute("UPDATE subscriptions SET thumbnail=? WHERE id=?", (thumbnail, sub_id))
    con.close()


def delete_subscription(sub_id):
    con = connect()
    with con:
        cur = con.execute("DELETE FROM subscriptions WHERE id=?", (sub_id,))
        deleted = cur.rowcount
    con.close()
    return deleted > 0


# ---- watch history ----

def add_history(platform, item_id, title, source_id, source_name, thumbnail, url):
    con = connect()
    with con:
        con.execute(
            "INSERT INTO history (platform, item_id, title, source_id, source_name, thumbnail, url, watched_at) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?) "
            "ON CONFLICT(item_id) DO UPDATE SET watch_count=watch_count+1, watched_at=excluded.watched_at",
            (platform, item_id, title, source_id, source_name, thumbnail, url, int(time.time())),
        )
    con.close()


def get_history(platform=None, limit=200):
    con = connect()
    if platform:
        rows = con.execute(
            "SELECT * FROM history WHERE platform=? ORDER BY watched_at DESC LIMIT ?",
            (platform, limit),
        ).fetchall()
    else:
        rows = con.execute(
            "SELECT * FROM history ORDER BY watched_at DESC LIMIT ?", (limit,)
        ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def set_progress(item_id, position, duration):
    """Save a video's last playback position (seconds). Upserts so progress is
    kept even if the watch row was somehow not created first."""
    con = connect()
    with con:
        con.execute(
            "INSERT INTO history (platform, item_id, position, duration, watched_at) "
            "VALUES ('youtube', ?, ?, ?, ?) "
            "ON CONFLICT(item_id) DO UPDATE SET position=excluded.position, "
            "duration=excluded.duration",
            (item_id, position, duration, int(time.time())),
        )
    con.close()


def get_progress_map():
    """Map of item_id -> {position, duration} for every video with known length.
    Drives resume-from-where-you-left-off and tile progress bars everywhere."""
    con = connect()
    rows = con.execute(
        "SELECT item_id, position, duration FROM history WHERE duration > 0"
    ).fetchall()
    con.close()
    return {
        r["item_id"]: {"position": r["position"], "duration": r["duration"]}
        for r in rows
    }


def get_continue_watching(limit=30, ratio=0.95):
    """Videos started but not finished, newest first — drives the
    'Continue watching' shelf. >5s in so a stray click doesn't qualify."""
    con = connect()
    rows = con.execute(
        "SELECT * FROM history WHERE platform='youtube' AND duration > 0 "
        "AND position > 5 AND position < duration * ? "
        "ORDER BY watched_at DESC LIMIT ?",
        (ratio, limit),
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


# ---- saved (watch-later / bookmarks, cross-platform) ----

def add_saved(item):
    now = int(time.time())
    # An undo puts an entry back with the date it was first kept; anything else
    # (missing, nonsense, or in the future) is kept as of now.
    try:
        at = int(item.get("saved_at") or 0)
    except (TypeError, ValueError):
        at = 0
    if not 0 < at <= now:
        at = now
    con = connect()
    with con:
        con.execute(
            "INSERT INTO saved (platform, item_id, payload, saved_at) VALUES (?, ?, ?, ?) "
            "ON CONFLICT(item_id) DO UPDATE SET payload=excluded.payload",
            (item.get("platform"), item.get("id"), json.dumps(item), at),
        )
    con.close()


def import_saved(items):
    """Add many entries in one transaction, each with its own kept date. An id
    that's already saved is left as it is: what's here (and its note) wins.
    Returns (added, skipped)."""
    now = int(time.time())
    added = 0
    con = connect()
    try:
        with con:
            for item in items:
                try:
                    at = int(item.get("saved_at") or 0)
                except (TypeError, ValueError):
                    at = 0
                cur = con.execute(
                    "INSERT INTO saved (platform, item_id, payload, saved_at) VALUES (?, ?, ?, ?) "
                    "ON CONFLICT(item_id) DO NOTHING",
                    (item["platform"], item["id"], json.dumps(item), at if 0 < at <= now else now),
                )
                added += cur.rowcount
    finally:
        con.close()
    return added, len(items) - added


def update_saved(item_id, note=None, done=None):
    """Change a kept entry's note and/or done mark. Returns the entry, or None
    when nothing is saved under `item_id`."""
    con = connect()
    try:
        with con:
            row = con.execute("SELECT payload, saved_at FROM saved WHERE item_id=?", (item_id,)).fetchone()
            if not row:
                return None
            item = json.loads(row["payload"])
            if note is not None:
                item["note"] = note
            if done is not None:
                item["done_at"] = int(time.time()) if done else None
            con.execute("UPDATE saved SET payload=? WHERE item_id=?", (json.dumps(item), item_id))
    finally:
        con.close()
    return {**item, "saved_at": row["saved_at"]}


def remove_saved(item_id):
    con = connect()
    with con:
        cur = con.execute("DELETE FROM saved WHERE item_id=?", (item_id,))
        n = cur.rowcount
    con.close()
    return n


def list_saved(platform=None, limit=500):
    con = connect()
    if platform:
        rows = con.execute(
            "SELECT payload, saved_at FROM saved WHERE platform=? ORDER BY saved_at DESC LIMIT ?",
            (platform, limit),
        ).fetchall()
    else:
        rows = con.execute(
            "SELECT payload, saved_at FROM saved ORDER BY saved_at DESC LIMIT ?", (limit,)
        ).fetchall()
    con.close()
    # saved_at rides along so the Saved page can say when each was kept
    return [{**json.loads(r["payload"]), "saved_at": r["saved_at"]} for r in rows]


# ---- the archive (local second brain) ----

def brain_enqueue(item):
    """Queue a video for transcription + indexing. `item` is a normalized feed
    item ({id, platform, title, source, thumbnail, url, extra}). Idempotent: a
    doc that already exists is left as-is (re-queue only if it errored)."""
    item_id = item.get("id")
    if not item_id:
        return None
    vid = (item.get("extra") or {}).get("video_id")
    con = connect()
    with con:
        con.execute(
            "INSERT INTO brain_docs "
            "(item_id, platform, title, source_id, source_name, thumbnail, url, added_at, status) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'queued') "
            "ON CONFLICT(item_id) DO UPDATE SET "
            "  status=CASE WHEN brain_docs.status='error' THEN 'queued' ELSE brain_docs.status END, "
            "  error=CASE WHEN brain_docs.status='error' THEN NULL ELSE brain_docs.error END, "
            "  title=COALESCE(excluded.title, brain_docs.title)",
            (
                item_id,
                item.get("platform") or "youtube",
                item.get("title"),
                (item.get("extra") or {}).get("channel_id"),
                item.get("source"),
                item.get("thumbnail")
                or (f"https://i.ytimg.com/vi/{vid}/hqdefault.jpg" if vid else None),
                item.get("url")
                or (f"https://www.youtube.com/watch?v={vid}" if vid else None),
                int(time.time()),
            ),
        )
    row = con.execute("SELECT * FROM brain_docs WHERE item_id=?", (item_id,)).fetchone()
    con.close()
    return dict(row) if row else None


def brain_next_queued():
    """The oldest doc still waiting to be processed (FIFO), or None."""
    con = connect()
    row = con.execute(
        "SELECT * FROM brain_docs WHERE status='queued' ORDER BY added_at LIMIT 1"
    ).fetchone()
    con.close()
    return dict(row) if row else None


def brain_set_status(item_id, status, error=None):
    con = connect()
    with con:
        con.execute(
            "UPDATE brain_docs SET status=?, error=? WHERE item_id=?",
            (status, error, item_id),
        )
    con.close()


def brain_save_transcript(item_id, lang, transcript, duration=None):
    con = connect()
    with con:
        con.execute(
            "UPDATE brain_docs SET lang=?, transcript=?, duration=COALESCE(?, duration) "
            "WHERE item_id=?",
            (lang, transcript, duration, item_id),
        )
    con.close()


def brain_save_chunks(doc_id, item_id, chunks):
    """Replace a doc's chunk rows. `chunks` = [{idx, t_start, t_end, text, embedding}],
    where embedding is raw bytes (packed float32) or None."""
    con = connect()
    with con:
        con.execute("DELETE FROM brain_chunks WHERE doc_id=?", (doc_id,))
        con.executemany(
            "INSERT INTO brain_chunks (doc_id, item_id, idx, t_start, t_end, text, embedding) "
            "VALUES (?, ?, ?, ?, ?, ?, ?)",
            [
                (doc_id, item_id, c["idx"], c["t_start"], c.get("t_end"),
                 c["text"], c.get("embedding"))
                for c in chunks
            ],
        )
    con.close()


def brain_mark_ready(item_id):
    con = connect()
    with con:
        con.execute(
            "UPDATE brain_docs SET status='ready', error=NULL, indexed_at=? WHERE item_id=?",
            (int(time.time()), item_id),
        )
    con.close()


def brain_set_summary(item_id, text):
    con = connect()
    with con:
        con.execute("UPDATE brain_docs SET summary=? WHERE item_id=?", (text, item_id))
    con.close()


def brain_get(item_id, with_chunks=False):
    con = connect()
    row = con.execute("SELECT * FROM brain_docs WHERE item_id=?", (item_id,)).fetchone()
    if not row:
        con.close()
        return None
    doc = dict(row)
    if with_chunks:
        chunks = con.execute(
            "SELECT idx, t_start, t_end, text FROM brain_chunks WHERE doc_id=? ORDER BY idx",
            (doc["id"],),
        ).fetchall()
        doc["chunks"] = [dict(c) for c in chunks]
    con.close()
    return doc


def brain_list(status=None, limit=500):
    con = connect()
    if status:
        rows = con.execute(
            "SELECT item_id, platform, title, source_name, thumbnail, url, duration, "
            "status, error, added_at, indexed_at, (summary IS NOT NULL) AS has_summary "
            "FROM brain_docs WHERE status=? ORDER BY COALESCE(indexed_at, added_at) DESC LIMIT ?",
            (status, limit),
        ).fetchall()
    else:
        rows = con.execute(
            "SELECT item_id, platform, title, source_name, thumbnail, url, duration, "
            "status, error, added_at, indexed_at, (summary IS NOT NULL) AS has_summary "
            "FROM brain_docs ORDER BY COALESCE(indexed_at, added_at) DESC LIMIT ?",
            (limit,),
        ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def brain_counts():
    con = connect()
    rows = con.execute(
        "SELECT status, COUNT(*) AS n FROM brain_docs GROUP BY status"
    ).fetchall()
    con.close()
    return {r["status"]: r["n"] for r in rows}


def brain_all_vectors():
    """Every embedded chunk with its raw vector bytes, joined to its doc's
    display fields — the corpus brute-force semantic search scans."""
    con = connect()
    rows = con.execute(
        "SELECT c.item_id, c.idx, c.t_start, c.t_end, c.text, c.embedding, "
        "       d.title, d.source_name, d.thumbnail "
        "FROM brain_chunks c JOIN brain_docs d ON d.id = c.doc_id "
        "WHERE c.embedding IS NOT NULL"
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def brain_context(item_ids):
    """Per-video context for a handful of chunk hits, keyed by item_id:
    display fields, the LLM TL;DR, transcript language, chunk count, and when
    the reader actually watched it. Deliberately *not* folded into
    `brain_all_vectors` — that query scans the whole corpus on every search, so
    it stays narrow; this one only ever sees the top-k item ids."""
    ids = list(dict.fromkeys(i for i in (item_ids or []) if i))
    if not ids:
        return {}
    marks = ",".join("?" * len(ids))
    con = connect()
    rows = con.execute(
        "SELECT d.item_id, d.title, d.source_name, d.url, d.duration, d.lang, "
        "       d.summary, d.indexed_at, h.watched_at, h.watch_count, "
        "       (SELECT COUNT(*) FROM brain_chunks c WHERE c.doc_id = d.id) AS chunk_count "
        "FROM brain_docs d LEFT JOIN history h ON h.item_id = d.item_id "
        f"WHERE d.item_id IN ({marks})",
        ids,
    ).fetchall()
    con.close()
    return {r["item_id"]: dict(r) for r in rows}


def brain_doc_vectors(item_id):
    """One doc's embedded chunks — the corpus narrowed to a single video, for
    when the caller already knows which video it wants to read."""
    con = connect()
    rows = con.execute(
        "SELECT idx, t_start, t_end, text, embedding FROM brain_chunks "
        "WHERE item_id=? AND embedding IS NOT NULL ORDER BY idx",
        (item_id,),
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def brain_chunk_window(item_id, idx, radius):
    """The chunks surrounding one hit (idx ± radius), in transcript order.

    Lets the ask flow zoom in on a promising excerpt and read what was actually
    said either side of it — retrieval returns a 45-second keyhole, and the
    sentence that answers the question is often just past its edge."""
    con = connect()
    rows = con.execute(
        "SELECT idx, t_start, t_end, text FROM brain_chunks "
        "WHERE item_id=? AND idx BETWEEN ? AND ? ORDER BY idx",
        (item_id, int(idx) - int(radius), int(idx) + int(radius)),
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def brain_keyword_search(query, limit=20):
    """LIKE fallback over chunk text when embeddings/Ollama are unavailable."""
    con = connect()
    rows = con.execute(
        "SELECT c.item_id, c.t_start, c.t_end, c.text, d.title, d.source_name, d.thumbnail "
        "FROM brain_chunks c JOIN brain_docs d ON d.id = c.doc_id "
        "WHERE c.text LIKE ? ORDER BY c.t_start LIMIT ?",
        (f"%{query}%", limit),
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def brain_ready_since(since_ts, limit=200):
    """Docs that became ready at/after a timestamp — feeds the digest."""
    con = connect()
    rows = con.execute(
        "SELECT item_id, title, source_name, summary, transcript, indexed_at "
        "FROM brain_docs WHERE status='ready' AND indexed_at >= ? "
        "ORDER BY indexed_at DESC LIMIT ?",
        (int(since_ts), limit),
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def brain_delete(item_id):
    con = connect()
    with con:
        con.execute("DELETE FROM brain_chunks WHERE item_id=?", (item_id,))
        cur = con.execute("DELETE FROM brain_docs WHERE item_id=?", (item_id,))
        n = cur.rowcount
    con.close()
    return n


# ---- the edition (daily paper) ----

def feed_vectors_missing(item_ids, model):
    """Subset of item_ids with no stored vector for this embed model. One query;
    the working set is capped upstream so the IN list stays small."""
    if not item_ids:
        return set()
    con = connect()
    marks = ",".join("?" * len(item_ids))
    rows = con.execute(
        f"SELECT item_id FROM feed_vectors WHERE item_id IN ({marks}) "
        "AND vector IS NOT NULL AND model=?",
        (*item_ids, model),
    ).fetchall()
    con.close()
    have = {r["item_id"] for r in rows}
    return set(item_ids) - have


def feed_vectors_save(rows):
    """rows = [{item_id, platform, title, snippet, url, source_id, source_name,
    thumbnail, score, comments, published_at, vector(bytes), model}]."""
    if not rows:
        return
    now = int(time.time())
    con = connect()
    with con:
        con.executemany(
            "INSERT OR REPLACE INTO feed_vectors "
            "(item_id, platform, title, snippet, url, source_id, source_name, "
            " thumbnail, score, comments, published_at, vector, model, embedded_at) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            [
                (r["item_id"], r["platform"], r.get("title"), r.get("snippet"),
                 r.get("url"), r.get("source_id"), r.get("source_name"),
                 r.get("thumbnail"), r.get("score"), r.get("comments"),
                 r.get("published_at"), r.get("vector"), r.get("model"), now)
                for r in rows
            ],
        )
    con.close()


def feed_vectors_get(item_ids, model):
    """item_id -> raw vector bytes, for the ids that have one under this model."""
    if not item_ids:
        return {}
    con = connect()
    marks = ",".join("?" * len(item_ids))
    rows = con.execute(
        f"SELECT item_id, vector FROM feed_vectors WHERE item_id IN ({marks}) "
        "AND vector IS NOT NULL AND model=?",
        (*item_ids, model),
    ).fetchall()
    con.close()
    return {r["item_id"]: r["vector"] for r in rows}


def feed_vectors_prune(max_age=14 * 86400):
    con = connect()
    with con:
        con.execute(
            "DELETE FROM feed_vectors WHERE embedded_at < ?",
            (int(time.time()) - max_age,),
        )
    con.close()


def edition_save(date, status, model, sources, build_ms, payload):
    """Persist one built paper (payload = the complete render-ready dict)."""
    con = connect()
    with con:
        con.execute(
            "INSERT INTO editions (date, status, model, sources, build_ms, payload, built_at) "
            "VALUES (?, ?, ?, ?, ?, ?, ?) "
            "ON CONFLICT(date) DO UPDATE SET status=excluded.status, "
            "model=excluded.model, sources=excluded.sources, "
            "build_ms=excluded.build_ms, payload=excluded.payload, "
            "built_at=excluded.built_at",
            (date, status, model, sources, build_ms, json.dumps(payload),
             int(time.time())),
        )
    con.close()


def edition_latest():
    """The newest paper's payload, or None. One row — the reader hot path."""
    con = connect()
    row = con.execute(
        "SELECT payload FROM editions ORDER BY date DESC LIMIT 1"
    ).fetchone()
    con.close()
    return json.loads(row["payload"]) if row else None


def edition_get(date):
    con = connect()
    row = con.execute(
        "SELECT payload FROM editions WHERE date=?", (date,)
    ).fetchone()
    con.close()
    return json.loads(row["payload"]) if row else None


def edition_list(limit=60):
    """Meta only — the archive drawer must never drag payloads across a query."""
    con = connect()
    rows = con.execute(
        "SELECT date, status, model, sources, build_ms, built_at "
        "FROM editions ORDER BY date DESC LIMIT ?",
        (limit,),
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def edition_prune(keep=90):
    con = connect()
    with con:
        con.execute(
            "DELETE FROM editions WHERE date NOT IN "
            "(SELECT date FROM editions ORDER BY date DESC LIMIT ?)",
            (keep,),
        )
    con.close()


# ---- oauth ----

def get_oauth(provider):
    con = connect()
    row = con.execute("SELECT * FROM oauth WHERE provider=?", (provider,)).fetchone()
    con.close()
    return dict(row) if row else None


def set_oauth_credentials(provider, client_id, client_secret):
    con = connect()
    with con:
        con.execute(
            "INSERT INTO oauth (provider, client_id, client_secret) VALUES (?, ?, ?) "
            "ON CONFLICT(provider) DO UPDATE SET client_id=excluded.client_id, "
            "client_secret=excluded.client_secret, access_token=NULL, "
            "refresh_token=NULL, expires_at=NULL, scopes=NULL",
            (provider, client_id, client_secret),
        )
    con.close()


def set_oauth_tokens(provider, access_token, refresh_token, expires_at, scopes=None):
    con = connect()
    with con:
        if refresh_token:
            con.execute(
                "UPDATE oauth SET access_token=?, refresh_token=?, expires_at=?, scopes=? "
                "WHERE provider=?",
                (access_token, refresh_token, expires_at, scopes, provider),
            )
        else:
            con.execute(
                "UPDATE oauth SET access_token=?, expires_at=? WHERE provider=?",
                (access_token, expires_at, provider),
            )
    con.close()


def set_oauth_token(provider, access_token, scopes=None):
    """Store a ready-made access token with no OAuth client behind it — a GitHub
    personal access token, or the GitHub CLI's own sign-in. Replaces any row."""
    con = connect()
    with con:
        con.execute(
            "INSERT INTO oauth (provider, client_id, client_secret, access_token, scopes) "
            "VALUES (?, '', '', ?, ?) ON CONFLICT(provider) DO UPDATE SET client_id='', "
            "client_secret='', access_token=excluded.access_token, refresh_token=NULL, "
            "expires_at=NULL, scopes=excluded.scopes",
            (provider, access_token, scopes),
        )
    con.close()


def delete_oauth(provider):
    con = connect()
    with con:
        con.execute("DELETE FROM oauth WHERE provider=?", (provider,))
    con.close()
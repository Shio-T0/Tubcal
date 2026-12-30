//! Writes to `manga`.

use sqlx::SqliteConnection;

use crate::error::ApiResult;

/// The columns a source describes. The JSON columns hold array text.
pub struct MangaFields<'a> {
	pub title: &'a str,
	pub authors: &'a str,
	pub artists: &'a str,
	pub description: Option<&'a str>,
	pub tags: &'a str,
	pub status: i64,
	pub content_rating: i64,
	pub viewer: i64,
	pub cover_url: Option<&'a str>,
	pub url: Option<&'a str>,
	pub initialized: bool,
	pub update_strategy: i64,
}

/// Timestamps the caller stamps with a source upsert
pub struct FetchTimes {
	pub next_update_time: Option<i64>,
	pub last_fetched_at: Option<i64>,
	pub chapters_last_fetched_at: Option<i64>,
	pub now: i64,
}

/// A refresh revives a trashed row. `next_update_is_fallback` survives only an unchanged value, so a
/// derived deadline the source merely echoes back stays derived; the fetch times are stamped apart,
/// because only the caller knows which fetches happened.
pub(crate) async fn upsert_from_source(conn: &mut SqliteConnection, source_id: i64,
	key: &str,
	manga: &MangaFields<'_>,
	times: &FetchTimes,
) -> ApiResult<()> {
	sqlx::query(
		"INSERT INTO manga (source_id, key, title, authors, artists, description, tags, status,
		 content_rating, viewer, cover_url, url, initialized, update_strategy, next_update_time,
		 last_fetched_at, chapters_last_fetched_at, created_at)
		 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
		 ON CONFLICT (source_id, key) DO UPDATE SET
		 title = excluded.title, authors = excluded.authors, artists = excluded.artists,
		 description = excluded.description, tags = excluded.tags, status = excluded.status,
		 content_rating = excluded.content_rating, viewer = excluded.viewer,
		 cover_url = excluded.cover_url,
		 url = excluded.url, initialized = excluded.initialized,
		 trashed_at = NULL,
		 update_strategy = excluded.update_strategy,
		 next_update_time = excluded.next_update_time,
		 next_update_is_fallback = CASE
		 WHEN manga.next_update_time IS excluded.next_update_time THEN manga.next_update_is_fallback
		 ELSE 0 END,
		 created_at = manga.created_at",
	)
	.bind(source_id)
	.bind(key)
	.bind(manga.title)
	.bind(manga.authors)
	.bind(manga.artists)
	.bind(manga.description)
	.bind(manga.tags)
	.bind(manga.status)
	.bind(manga.content_rating)
	.bind(manga.viewer)
	.bind(manga.cover_url)
	.bind(manga.url)
	.bind(manga.initialized)
	.bind(manga.update_strategy)
	.bind(times.next_update_time)
	.bind(times.last_fetched_at)
	.bind(times.chapters_last_fetched_at)
	.bind(times.now)
	.execute(&mut *conn)
	.await?;
	Ok(())
}

/// Returns false when another row holds the key, leaving this one unchanged
pub(crate) async fn try_rekey(conn: &mut SqliteConnection, id: i64, key: &str) -> ApiResult<bool> {
	match sqlx::query("UPDATE manga SET key = ? WHERE id = ?").bind(key).bind(id).execute(conn).await {
		Ok(_) => Ok(true),
		Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Ok(false),
		Err(e) => Err(e.into()),
	}
}

pub(crate) async fn trash(conn: &mut SqliteConnection, id: i64, now: i64) -> ApiResult<()> {
	sqlx::query("UPDATE manga SET trashed_at = ? WHERE id = ? AND trashed_at IS NULL")
		.bind(now)
		.bind(id)
		.execute(&mut *conn)
		.await?;
	Ok(())
}

pub(crate) async fn insert_local(conn: &mut SqliteConnection, source_id: i64,
	key: &str,
	title: String,
	mtime: i64,
	kind: &str,
	now: i64,
) -> ApiResult<i64> {
	let id = sqlx::query("INSERT INTO manga (source_id, key, title, scan_mtime, local_entry_kind, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, NULL)")
		.bind(source_id)
		.bind(key)
		.bind(title)
		.bind(mtime)
		.bind(kind)
		.bind(now)
		.execute(&mut *conn)
		.await?
		.last_insert_rowid();
	Ok(id)
}

pub(crate) async fn backfill_entry_kind(conn: &mut SqliteConnection, id: i64, kind: &str) -> ApiResult<()> {
	sqlx::query("UPDATE manga SET local_entry_kind = ? WHERE id = ? AND local_entry_kind IS NULL")
		.bind(kind)
		.bind(id)
		.execute(&mut *conn)
		.await?;
	Ok(())
}

/// Records a changed local entry and revives it if trashed; `reinitialize` sends it back through metadata analysis
pub(crate) async fn mark_scanned(conn: &mut SqliteConnection, id: i64,
	mtime: i64,
	kind: &str,
	reinitialize: bool,
) -> ApiResult<()> {
	let sql = if reinitialize {
		"UPDATE manga SET scan_mtime = ?, local_entry_kind = ?, trashed_at = NULL, initialized = 0 WHERE id = ?"
	} else {
		"UPDATE manga SET scan_mtime = ?, local_entry_kind = ?, trashed_at = NULL WHERE id = ?"
	};
	sqlx::query(sql).bind(mtime).bind(kind).bind(id).execute(&mut *conn).await?;
	Ok(())
}

pub(crate) async fn set_updated_at(conn: &mut SqliteConnection, id: i64, at: i64) -> ApiResult<()> {
	sqlx::query("UPDATE manga SET updated_at = ? WHERE id = ?").bind(at).bind(id).execute(&mut *conn).await?;
	Ok(())
}

pub(crate) async fn set_last_fetched_at(conn: &mut SqliteConnection, id: i64, at: i64) -> ApiResult<()> {
	sqlx::query("UPDATE manga SET last_fetched_at = ? WHERE id = ?").bind(at).bind(id).execute(&mut *conn).await?;
	Ok(())
}

pub(crate) async fn set_chapters_fetched_at(conn: &mut SqliteConnection, id: i64, at: i64) -> ApiResult<()> {
	sqlx::query("UPDATE manga SET chapters_last_fetched_at = ? WHERE id = ?")
		.bind(at)
		.bind(id)
		.execute(&mut *conn)
		.await?;
	Ok(())
}


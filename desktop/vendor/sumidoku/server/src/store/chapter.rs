//! Writes to `chapter`.

use sqlx::SqliteConnection;

use crate::error::ApiResult;

/// The columns a source describes
pub struct ChapterFields<'a> {
	pub key: &'a str,
	pub title: Option<&'a str>,
	pub number: Option<f64>,
	pub volume: Option<f64>,
	/// JSON array text
	pub scanlators: &'a str,
	pub language: Option<&'a str>,
	pub thumbnail: Option<&'a str>,
	pub url: Option<&'a str>,
	pub date_uploaded: Option<i64>,
	pub source_order: i64,
	pub locked: bool,
}

/// A refresh rewrites everything the source owns and revives a trashed row; `page_count` and the
/// fetch times stay with the local row.
pub async fn upsert_from_source(conn: &mut SqliteConnection, manga_id: i64, chapter: &ChapterFields<'_>, now: i64) -> ApiResult<()> {
	sqlx::query(
		"INSERT INTO chapter (manga_id, key, title, number, volume, scanlators, language, thumbnail, url,
		 date_uploaded, source_order, locked, fetched_at, created_at)
		 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
		 ON CONFLICT (manga_id, key) DO UPDATE SET
		 title = excluded.title, number = excluded.number, volume = excluded.volume,
		 scanlators = excluded.scanlators, language = excluded.language,
		 thumbnail = excluded.thumbnail, url = excluded.url,
		 date_uploaded = excluded.date_uploaded, source_order = excluded.source_order,
		 locked = excluded.locked, fetched_at = chapter.fetched_at, created_at = chapter.created_at,
		 trashed_at = NULL",
	)
	.bind(manga_id)
	.bind(chapter.key)
	.bind(chapter.title)
	.bind(chapter.number)
	.bind(chapter.volume)
	.bind(chapter.scanlators)
	.bind(chapter.language)
	.bind(chapter.thumbnail)
	.bind(chapter.url)
	.bind(chapter.date_uploaded)
	.bind(chapter.source_order)
	.bind(chapter.locked)
	.bind(now)
	.bind(now)
	.execute(conn)
	.await?;
	Ok(())
}

pub async fn delete(conn: &mut SqliteConnection, id: i64) -> ApiResult<()> {
	sqlx::query("DELETE FROM chapter WHERE id = ?").bind(id).execute(conn).await?;
	Ok(())
}

/// A new key means new pages, so the count resets and a trashed row comes back
pub(crate) async fn rekey(conn: &mut SqliteConnection, id: i64, key: &str) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET key = ?, page_count = 0, trashed_at = NULL WHERE id = ?")
		.bind(key)
		.bind(id)
		.execute(&mut *conn)
		.await?;
	Ok(())
}

/// Returns false when another row holds the key, leaving this one unchanged
pub(crate) async fn try_set_key(conn: &mut SqliteConnection, id: i64, key: &str) -> ApiResult<bool> {
	match sqlx::query("UPDATE chapter SET key = ? WHERE id = ?").bind(key).bind(id).execute(conn).await {
		Ok(_) => Ok(true),
		Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Ok(false),
		Err(e) => Err(e.into()),
	}
}

pub(crate) async fn lock(conn: &mut SqliteConnection, id: i64) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET locked = 1 WHERE id = ?").bind(id).execute(&mut *conn).await?;
	Ok(())
}

/// Returns whether this call trashed it: the first stamp survives later scans as the "gone since" time
pub(crate) async fn trash(conn: &mut SqliteConnection, id: i64, now: i64) -> ApiResult<bool> {
	let changed = sqlx::query("UPDATE chapter SET trashed_at = ? WHERE id = ? AND trashed_at IS NULL")
		.bind(now)
		.bind(id)
		.execute(conn)
		.await?
		.rows_affected();
	Ok(changed > 0)
}

pub(crate) async fn trash_manga(conn: &mut SqliteConnection, manga_id: i64, now: i64) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET trashed_at = ? WHERE manga_id = ? AND trashed_at IS NULL")
		.bind(now)
		.bind(manga_id)
		.execute(conn)
		.await?;
	Ok(())
}

pub(crate) async fn set_page_info(
	conn: &mut SqliteConnection,
	id: i64,
	page_count: i64,
	epub_divina_compatible: Option<bool>,
) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET page_count = ?, epub_divina_compatible = ? WHERE id = ?")
		.bind(page_count)
		.bind(epub_divina_compatible)
		.bind(id)
		.execute(&mut *conn)
		.await?;
	Ok(())
}

pub(crate) async fn set_title_by_key(conn: &mut SqliteConnection, manga_id: i64, key: &str, title: &str) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET title = ? WHERE manga_id = ? AND key = ?").bind(title).bind(manga_id).bind(key).execute(conn).await?;
	Ok(())
}

pub(crate) async fn set_scanlators_by_key(conn: &mut SqliteConnection, manga_id: i64, key: &str, scanlators: &str) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET scanlators = ? WHERE manga_id = ? AND key = ?").bind(scanlators).bind(manga_id).bind(key).execute(conn).await?;
	Ok(())
}

pub(crate) async fn set_epub_compatible_by_key(conn: &mut SqliteConnection,
	manga_id: i64,
	key: &str,
	compatible: Option<bool>,
) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET epub_divina_compatible = ? WHERE manga_id = ? AND key = ?")
		.bind(compatible)
		.bind(manga_id)
		.bind(key)
		.execute(conn)
		.await?;
	Ok(())
}

pub(crate) async fn clear_analyzed(conn: &mut SqliteConnection, id: i64) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET pages_analyzed_at = NULL WHERE id = ?").bind(id).execute(conn).await?;
	Ok(())
}

pub(crate) async fn clear_manga_analyzed(conn: &mut SqliteConnection, manga_id: i64) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET pages_analyzed_at = NULL WHERE manga_id = ? AND pages_analyzed_at IS NOT NULL")
		.bind(manga_id)
		.execute(conn)
		.await?;
	Ok(())
}

/// A chapter still at zero pages is settled until a scan sees its manga change
pub(crate) async fn stamp_empty_analyzed(conn: &mut SqliteConnection, id: i64, at: i64) -> ApiResult<()> {
	sqlx::query("UPDATE chapter SET pages_analyzed_at = ? WHERE id = ? AND page_count = 0")
		.bind(at)
		.bind(id)
		.execute(conn)
		.await?;
	Ok(())
}

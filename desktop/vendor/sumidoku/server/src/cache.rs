//! The page lists and the pages a source made itself, kept under a budget: the least recently read
//! chapters go first. Pages from the web aren't kept here, Read has its own for those.

use crate::error::{ApiError, ApiResult};
use crate::model::unix_now;
use crate::state::AppState;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

/// A chapter read this recently is never dropped (seconds)
const IN_USE: i64 = 300;

/// The revision is stable between rebuilds and changes whenever that chapter's pages do.
pub async fn chapter_revision(pool: &SqlitePool, chapter_id: i64) -> ApiResult<i64> {
	let revision: Option<i64> = sqlx::query_scalar("SELECT revision FROM chapter_cache_state WHERE chapter_id = ?")
		.bind(chapter_id)
		.fetch_optional(pool)
		.await?;
	match revision {
		Some(revision) => Ok(revision),
		None => Ok(sqlx::query_scalar("SELECT revision FROM chapter_cache_meta WHERE id=1").fetch_one(pool).await?),
	}
}

/// Writes down what a chapter takes up now, under a new revision
pub async fn publish_chapter(state: &Arc<AppState>, chapter_id: i64) -> ApiResult<()> {
	let bytes = chapter_bytes(state, chapter_id).await?;
	let mut tx = crate::db::begin_write(&state.pool).await?;
	let revision: i64 =
		sqlx::query_scalar("UPDATE chapter_cache_meta SET revision=revision+1 WHERE id=1 RETURNING revision")
			.fetch_one(&mut *tx)
			.await?;
	sqlx::query(
		"INSERT INTO chapter_cache_state(chapter_id, bytes, accessed_at, revision) VALUES (?, ?, ?, ?)
		 ON CONFLICT(chapter_id) DO UPDATE SET bytes=excluded.bytes, accessed_at=excluded.accessed_at,
		 revision=excluded.revision, last_error=NULL",
	)
	.bind(chapter_id)
	.bind(bytes)
	.bind(unix_now())
	.bind(revision)
	.execute(&mut *tx)
	.await?;
	tx.commit().await?;
	Ok(())
}

async fn chapter_bytes(state: &AppState, chapter_id: i64) -> ApiResult<i64> {
	let rows: i64 =
		sqlx::query_scalar("SELECT coalesce(sum(length(CAST(content AS BLOB))),0) FROM page WHERE chapter_id=?")
			.bind(chapter_id)
			.fetch_one(&state.pool)
			.await?;
	let dir = state.config.page_blobs_dir().join(chapter_id.to_string());
	let files = blocking("chapter cache scan", move || dir_bytes(&dir)).await?;
	Ok(rows.saturating_add(files))
}

async fn blocking<T: Send + 'static>(
	what: &str,
	work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> ApiResult<T> {
	tokio::task::spawn_blocking(work)
		.await
		.map_err(|error| ApiError::internal(format!("{what} failed: {error}")))?
		.map_err(|error| ApiError::internal(format!("{what} failed: {error}")))
}

/// The files of one chapter lie side by side
fn dir_bytes(dir: &Path) -> std::io::Result<i64> {
	let entries = match std::fs::read_dir(dir) {
		Ok(entries) => entries,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
		Err(error) => return Err(error),
	};
	let mut bytes = 0i64;
	for entry in entries {
		bytes = bytes.saturating_add(entry?.metadata()?.len().min(i64::MAX as u64) as i64);
	}
	Ok(bytes)
}

/// Recency is advisory and must never make a readable chapter fail.
pub async fn touch_best_effort(pool: &SqlitePool, chapter_id: i64) {
	let touched = sqlx::query(
		"INSERT INTO chapter_cache_state(chapter_id, bytes, accessed_at) VALUES (?, 0, ?)
		 ON CONFLICT(chapter_id) DO UPDATE SET accessed_at=excluded.accessed_at",
	)
	.bind(chapter_id)
	.bind(unix_now())
	.execute(pool)
	.await;
	if let Err(error) = touched {
		tracing::warn!(chapter_id, "chapter cache recency update failed: {error}");
	}
}

/// At start: files a crash left behind go, and those of chapters that are no more. It runs in the
/// background, under the lease that keeps every reader and download out meanwhile.
pub async fn reconcile_all(state: &Arc<AppState>) -> ApiResult<()> {
	let _lease = state.chapter_cache_gate.write().await;
	let known: HashSet<i64> = sqlx::query_scalar("SELECT id FROM chapter").fetch_all(&state.pool).await?.into_iter().collect();
	let root = state.config.page_blobs_dir();
	blocking("chapter cache clean-up", move || sweep(&root, &known)).await
}

fn sweep(root: &Path, known: &HashSet<i64>) -> std::io::Result<()> {
	for entry in std::fs::read_dir(root)? {
		let entry = entry?;
		let name = entry.file_name().to_string_lossy().into_owned();
		// the pages from before a refresh that never finished are still good
		let id = name.strip_suffix(".previous").and_then(|id| id.parse::<i64>().ok());
		if let Some(id) = id.filter(|id| known.contains(id)) {
			let current = root.join(id.to_string());
			if !current.exists() {
				std::fs::rename(entry.path(), current)?;
				continue;
			}
		}
		if name.parse::<i64>().is_ok_and(|id| known.contains(&id)) {
			continue;
		}
		if entry.file_type()?.is_dir() {
			std::fs::remove_dir_all(entry.path())?;
		} else {
			std::fs::remove_file(entry.path())?;
		}
	}
	Ok(())
}

/// Brings the total back under the budget, the longest unread first. A per-chapter write lease skips
/// what a reader or a download is using.
pub async fn enforce_limit(state: &Arc<AppState>) -> ApiResult<()> {
	let Some(_collector) = state.try_chapter_cache_collect() else {
		return Ok(());
	};
	let Ok(_shared) = state.chapter_cache_gate.try_read() else {
		return Ok(());
	};
	let mut used: i64 =
		sqlx::query_scalar("SELECT coalesce(sum(bytes),0) FROM chapter_cache_state").fetch_one(&state.pool).await?;
	let max = state.config.chapter_cache_max_bytes;
	if used <= max {
		return Ok(());
	}
	let rows: Vec<(i64, i64)> = sqlx::query_as(
		"SELECT chapter_id, bytes FROM chapter_cache_state WHERE bytes > 0 AND accessed_at < ?
		 ORDER BY accessed_at ASC, chapter_id ASC",
	)
	.bind(unix_now() - IN_USE)
	.fetch_all(&state.pool)
	.await?;
	for (id, bytes) in rows {
		if used <= max {
			break;
		}
		let chapter_lock = state.chapter_cache_lock(id).await;
		let Ok(_chapter) = chapter_lock.try_write() else {
			continue;
		};
		// somebody may have opened it since the list was made
		let accessed: Option<i64> = sqlx::query_scalar("SELECT accessed_at FROM chapter_cache_state WHERE chapter_id=?")
			.bind(id)
			.fetch_optional(&state.pool)
			.await?;
		if accessed.is_none_or(|at| at >= unix_now() - IN_USE) {
			continue;
		}
		let dir = state.config.page_blobs_dir().join(id.to_string());
		match tokio::fs::remove_dir_all(&dir).await {
			Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
				tracing::warn!(chapter_id = id, "chapter cache removal failed: {error}");
				continue;
			}
			_ => {}
		}
		let mut tx = crate::db::begin_write(&state.pool).await?;
		sqlx::query("DELETE FROM page WHERE chapter_id = ?").bind(id).execute(&mut *tx).await?;
		crate::store::chapter::clear_analyzed(&mut tx, id).await?;
		tx.commit().await?;
		publish_chapter(state, id).await?;
		used -= bytes;
	}
	Ok(())
}

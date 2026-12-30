use crate::error::{ApiError, ApiResult};
use crate::model::{ChapterRow, MangaRow, PageRow, unix_now};
use crate::source::page_dimensions::{DIMENSION_HEAD_BYTES, PageDimensionUpdate, measure_with_fallback, persist_downloaded as persist_page_dimensions};
use crate::source::{chapter_row, manga_row};
use crate::state::AppState;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex, Notify};
use tokio::task::JoinSet;

/// Per-chapter retry cap (first attempt not counted), backoff 2/4/8s
const MAX_CHAPTER_RETRIES: u32 = 3;
/// Parallel page-image cap within a chapter
const PAGE_CONCURRENCY: usize = 5;

/// In-memory queue entry: no request context, so the row's ownership travels with the entry
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QueueEntry {
	chapter_id: i64,
	user_id: i64,
}

/// Download manager: serial within a source, parallel across sources, with a runtime cap on concurrent sources.
/// The state machine lives in the download table (queued → downloading → finished / error), recoverable across restarts.
pub struct DownloadManager {
	// Weak prevents a reference cycle: AppState holds this manager through a OnceCell
	state: Weak<AppState>,
	pool: SqlitePool,
	queue: Mutex<VecDeque<QueueEntry>>,
	notify: Notify,
	active_sources: Mutex<HashSet<i64>>,
	progress: Mutex<HashMap<i64, (i64, i64)>>,
	cancel: Mutex<HashSet<i64>>,
	/// An orphaned old artifact path from an active deletion is removed by its
	/// worker's dispatch owner after the attempt exits, never during packaging.
	cancelled_paths: Mutex<HashMap<i64, String>>,
	/// Artifact paths held by in-flight downloads, keyed to the owning chapter: two sources can run at once, so a
	/// finished row alone cannot tell a running download that another chapter is about to package the same path
	claimed_paths: Mutex<HashMap<String, i64>>,
	downloads_dir: PathBuf,
}

enum FinishMode {
	Update(i64),
	Upsert,
}

async fn persist_finished(
	pool: &SqlitePool,
	chapter_id: i64,
	user_id: i64,
	path: &str,
	mode: FinishMode,
) -> ApiResult<bool> {
	let now = unix_now();
	let mut tx = crate::db::begin_write(pool).await?;
	let applied = match mode {
		FinishMode::Update(attempt_id) => {
			sqlx::query(
				"UPDATE download SET status = 'finished', path = ?, error = NULL, dismissed_at = NULL, updated_at = ?
				 WHERE chapter_id = ? AND user_id = ? AND status = 'downloading' AND updated_at = ?",
			)
			.bind(path)
			.bind(now)
			.bind(chapter_id)
			.bind(user_id)
			.bind(attempt_id)
			.execute(&mut *tx)
			.await?
			.rows_affected() == 1
		}
		FinishMode::Upsert => {
			sqlx::query(
				"INSERT INTO download (chapter_id, user_id, status, format, path, created_at, updated_at, dismissed_at)
				 VALUES (?, ?, 'finished', 'cbz', ?, ?, ?, NULL)
				 ON CONFLICT (chapter_id, user_id) DO UPDATE SET
				 status = 'finished', format = excluded.format, path = excluded.path,
				 error = NULL, retries = 0, dismissed_at = NULL, updated_at = excluded.updated_at",
			)
			.bind(chapter_id)
			.bind(user_id)
			.bind(path)
			.bind(now)
			.bind(now)
			.execute(&mut *tx)
			.await?;
			true
		}
	};
	if !applied {
		tx.rollback().await?;
		return Ok(false);
	}
	crate::store::progress::set_downloaded(&mut tx, chapter_id, user_id, true).await?;
	tx.commit().await?;
	Ok(true)
}

impl DownloadManager {
	pub fn new(state: &Arc<AppState>) -> Arc<Self> {
		Arc::new(Self {
			state: Arc::downgrade(state),
			pool: state.pool.clone(),
			queue: Mutex::new(VecDeque::new()),
			notify: Notify::new(),
			active_sources: Mutex::new(HashSet::new()),
			progress: Mutex::new(HashMap::new()),
			cancel: Mutex::new(HashSet::new()),
			cancelled_paths: Mutex::new(HashMap::new()),
			claimed_paths: Mutex::new(HashMap::new()),
			downloads_dir: state.config.downloads_dir.clone(),
		})
	}

	pub async fn progress_of(&self, chapter_id: i64) -> Option<(i64, i64)> {
		self.progress.lock().await.get(&chapter_id).copied()
	}

	/// Existing artifact for the same chapter: reuse it and settle straight to finished
	async fn shared_artifact(&self, chapter_id: i64) -> Option<String> {
		let path: Option<String> = sqlx::query_scalar(
			"SELECT path FROM download
			 WHERE chapter_id = ? AND status = 'finished' AND path IS NOT NULL
			 ORDER BY updated_at DESC LIMIT 1",
		)
		.bind(chapter_id)
		.fetch_optional(&self.pool)
		.await
		.ok()?;
		let path = path?;
		let exists = tokio::fs::try_exists(product_path(&self.downloads_dir, &path)).await.ok()?;
		exists.then_some(path)
	}

	/// Settles a row reusing a shared artifact: no repackaging, the row goes straight to finished and gets the download flag
	async fn settle_finished(&self, chapter_id: i64, user_id: i64, path: &str) {
		let result = persist_finished(&self.pool, chapter_id, user_id, path, FinishMode::Upsert).await;
		if let Err(e) = result { tracing::warn!(chapter_id, "download shared-artifact settle failed: {}", e.message()); return; }
		self.cleanup_page_cache_after_finish(chapter_id).await;
	}

	/// A committed product supersedes derived/source page assets. Recheck under the chapter write
	/// lease so a concurrent removal or requeue cannot clean files for a stale completion.
	async fn cleanup_page_cache_after_finish(&self, chapter_id: i64) -> bool {
		let Some(state) = self.state.upgrade() else { return false; };
		let _cache_lease = state.chapter_cache_gate.read().await;
		let chapter_lock = state.chapter_cache_lock(chapter_id).await;
		let _chapter = chapter_lock.write().await;
		let product = match crate::download::finished_product(&state, chapter_id).await {
			Ok(Some(product)) => product,
			Ok(None) => return false,
			Err(error) => { tracing::warn!(chapter_id, "finished download recheck failed: {}", error.message()); return false; }
		};
		if let Err(error) = crate::download::product_entry_names(&state, &product).await {
			tracing::warn!(chapter_id, "finished download artifact is not usable; page cache retained: {}", error.message());
			return false;
		}
		let mut failures = Vec::new();
		for path in [
			state.config.page_blobs_dir().join(chapter_id.to_string()),
			state.config.page_blobs_dir().join(format!("{chapter_id}.previous")),
			state.config.page_blobs_dir().join(format!("{chapter_id}.staging")),
		] {
			let removal = match tokio::fs::symlink_metadata(&path).await {
				Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => tokio::fs::remove_dir_all(&path).await,
				Ok(_) => tokio::fs::remove_file(&path).await,
				Err(error) => Err(error),
			};
			if let Err(error) = removal
				&& error.kind() != std::io::ErrorKind::NotFound
			{
				failures.push(format!("{}: {error}", path.display()));
			}
		}
		let publish = crate::cache::publish_chapter(&state, chapter_id).await;
		let message = if let Err(error) = publish { Some(error.message().to_string()) }
			else if failures.is_empty() { None }
			else { Some(format!("download cache cleanup incomplete: {}", failures.join("; "))) };
		if let Some(message) = message {
			tracing::warn!(chapter_id, error = %message, "finished download cache cleanup failed");
			let _ = sqlx::query("UPDATE chapter_cache_state SET last_error=? WHERE chapter_id=?").bind(message).bind(chapter_id).execute(&self.pool).await;
		}
		true
	}

	/// Enqueues the deduped chapter list; rows belong to user_id, already finished/queued/running ones are skipped, error rows are reset and requeued
	pub async fn enqueue(self: &Arc<Self>, chapter_ids: &[i64], user_id: i64) -> Vec<i64> {
		let now = unix_now();
		let mut seen = HashSet::new();
		let mut queued = Vec::new();
		for &chapter_id in chapter_ids {
			if !seen.insert(chapter_id) {
				continue;
			}
			if let Some(path) = self.shared_artifact(chapter_id).await {
				self.settle_finished(chapter_id, user_id, &path).await;
				continue;
			}
			let status: Option<(String,)> =
				match sqlx::query_as("SELECT status FROM download WHERE chapter_id = ? AND user_id = ?")
					.bind(chapter_id)
					.bind(user_id)
					.fetch_optional(&self.pool)
					.await
				{
					Ok(row) => row,
					Err(e) => {
						tracing::warn!(chapter_id, "download enqueue query failed: {e}");
						continue;
					}
				};
			match status.map(|(s,)| s) {
				Some(s) if matches!(s.as_str(), "queued" | "downloading" | "finished") => {
					continue;
				}
				Some(_) => {
					let result = sqlx::query(
						"UPDATE download SET status = 'queued', error = NULL, retries = 0, dismissed_at = NULL,
						 format = 'cbz', updated_at = ? WHERE chapter_id = ? AND user_id = ?",
					)
					.bind(now)
					.bind(chapter_id)
					.bind(user_id)
					.execute(&self.pool)
					.await;
					if let Err(e) = result {
						tracing::warn!(chapter_id, "download requeue failed: {e}");
						continue;
					}
				}
				None => {
					// The FK rejects when the chapter does not exist; skip it
					let result = sqlx::query(
						"INSERT INTO download (chapter_id, user_id, status, format, created_at, updated_at)
						 VALUES (?, ?, 'queued', 'cbz', ?, ?)",
					)
					.bind(chapter_id)
					.bind(user_id)
					.bind(now)
					.bind(now)
					.execute(&self.pool)
					.await;
					if let Err(e) = result {
						tracing::warn!(chapter_id, "download enqueue failed: {e}");
						continue;
					}
				}
			}
			self.queue.lock().await.push_back(QueueEntry { chapter_id, user_id });
			queued.push(chapter_id);
		}
		if !queued.is_empty() {
			tracing::info!(requested = chapter_ids.len(), queued = queued.len(), "downloads queued");
			self.notify.notify_one();
		}
		queued
	}

	/// Startup recovery: rows left downloading by the last process exit count as unfinished and go back to queued
	pub async fn recover(self: &Arc<Self>) {
		let result = sqlx::query(
			"UPDATE download SET status = 'queued', updated_at = ? WHERE status = 'downloading'",
		)
		.bind(unix_now())
		.execute(&self.pool)
		.await;
		if let Err(e) = result {
			tracing::warn!("download recover failed: {e}");
		}
		self.reload_queue().await;
	}

	async fn reload_queue(self: &Arc<Self>) {
		let entries: Vec<QueueEntry> = match sqlx::query_as(
			"SELECT chapter_id, user_id FROM download WHERE status = 'queued'
			 ORDER BY created_at ASC, chapter_id ASC, user_id ASC",
		)
		.fetch_all(&self.pool)
		.await
		{
			Ok(rows) => rows
				.into_iter()
				.map(|(chapter_id, user_id)| QueueEntry { chapter_id, user_id })
				.collect(),
			Err(e) => {
				tracing::warn!("download queue reload failed: {e}");
				return;
			}
		};
		{
			let mut queue = self.queue.lock().await;
			queue.clear();
			queue.extend(entries);
		}
		self.notify.notify_one();
	}

	pub async fn mark_cancel(&self, chapter_id: i64) {
		self.cancel.lock().await.insert(chapter_id);
	}

	pub async fn remove_from_queue(&self, chapter_id: i64, user_id: i64) {
		self.queue
			.lock()
			.await
			.retain(|e| e.chapter_id != chapter_id || e.user_id != user_id);
	}

	pub(crate) async fn cleanup_tmp(&self, chapter_id: i64) {
		let _ =
			tokio::fs::remove_dir_all(self.downloads_dir.join(".tmp").join(chapter_id.to_string()))
				.await;
	}

	/// Remove an old orphan artifact only after the active worker has exited. The
	/// chapter lease protects a concurrent finished-product read; references are
	/// rechecked after acquiring it, with no database transaction held while waiting.
	async fn cleanup_cancelled_artifact(&self, chapter_id: i64) {
		let Some(path) = self.cancelled_paths.lock().await.remove(&chapter_id) else { return; };
		let state = self.state.upgrade();
		let _cache_lease = if let Some(state) = &state { Some(state.chapter_cache_gate.read().await) } else { None };
		let chapter_lock = if let Some(state) = &state { Some(state.chapter_cache_lock(chapter_id).await) } else { None };
		let _chapter = if let Some(lock) = &chapter_lock { Some(lock.write().await) } else { None };
		let claimed = self.claimed_paths.lock().await;
		if claimed.get(&path).is_some_and(|owner| *owner != chapter_id) {
			return;
		}
		let referenced = sqlx::query_scalar::<_, i64>("SELECT 1 FROM download WHERE path = ? LIMIT 1")
			.bind(&path).fetch_optional(&self.pool).await;
		match referenced {
			Ok(None) => { let _ = remove_path(&product_path(&self.downloads_dir, &path)).await; }
			Ok(Some(_)) => {}
			Err(error) => tracing::warn!(chapter_id, "active-delete artifact reference check failed: {error}"),
		}
	}

	async fn cleanup_attempt(&self, chapter_id: i64, path: Option<&str>) {
		self.progress.lock().await.remove(&chapter_id);
		self.cancel.lock().await.remove(&chapter_id);
		self.cleanup_tmp(chapter_id).await;
		let Some(path) = path else { return };
		let referenced = sqlx::query_as::<_, (i64,)>("SELECT 1 FROM download WHERE path = ? LIMIT 1")
			.bind(path)
			.fetch_optional(&self.pool)
			.await;
		match referenced {
			Ok(None) => {
				let _ = remove_path(&product_path(&self.downloads_dir, path)).await;
			}
			Ok(Some(_)) => {}
			Err(e) => tracing::warn!(chapter_id, "download artifact reference check failed: {e}"),
		}
	}

	/// Deletes a product with its row. The state test and deletion share one SQLite write transaction.
	pub async fn delete(&self, chapter_id: i64, user_id: i64) -> ApiResult<bool> {
		loop {
			let status: Option<String> = sqlx::query_scalar("SELECT status FROM download WHERE chapter_id=? AND user_id=?")
				.bind(chapter_id).bind(user_id).fetch_optional(&self.pool).await?;
			let Some(status) = status else { return Ok(false); };
			if status != "finished" {
				match self.delete_nonfinished_row(chapter_id, user_id).await? {
					Some(deleted) => return Ok(deleted),
					None => continue,
				}
			}

			// Only a finished product is authoritative for readers and needs exclusive
			// filesystem/cache removal. Never hold a DB transaction while waiting.
			let state = self.state.upgrade();
			let _cache_lease = if let Some(state) = &state {
				let mut read = Box::pin(state.chapter_cache_gate.read());
				tokio::select! {
					biased;
					guard = &mut read => Some(guard),
					_ = tokio::task::yield_now() => {
						let current: Option<String> = sqlx::query_scalar(
							"SELECT status FROM download WHERE chapter_id=? AND user_id=?",
						)
						.bind(chapter_id).bind(user_id).fetch_optional(&self.pool).await?;
						if current.as_deref() != Some("finished") {
							drop(read);
							continue;
						}
						Some(read.await)
					}
				}
			} else { None };
			let chapter_lock = if let Some(state) = &state { Some(state.chapter_cache_lock(chapter_id).await) } else { None };
			let _chapter = if let Some(lock) = &chapter_lock {
				let mut write = Box::pin(lock.clone().write_owned());
				tokio::select! {
					biased;
					guard = &mut write => Some(guard),
					_ = tokio::task::yield_now() => {
						// The writer is now queued. Recheck state without holding a DB
						// transaction; fair writer ordering prevents a new worker read lease
						// from slipping in after this check.
						let current: Option<String> = sqlx::query_scalar(
							"SELECT status FROM download WHERE chapter_id=? AND user_id=?",
						)
						.bind(chapter_id).bind(user_id).fetch_optional(&self.pool).await?;
						if current.as_deref() != Some("finished") {
							drop(write);
							continue;
						}
						Some(write.await)
					}
				}
			} else { None };
			let mut tx = crate::db::begin_write(&self.pool).await?;
			let row: Option<(String, Option<String>)> =
				sqlx::query_as("SELECT status, path FROM download WHERE chapter_id = ? AND user_id = ?")
					.bind(chapter_id).bind(user_id).fetch_optional(&mut *tx).await?;
			let Some((status, path)) = row else { tx.rollback().await?; return Ok(false); };
			if status != "finished" {
				tx.rollback().await?;
				continue;
			}
			let orphaned = Self::delete_row_in_transaction(&mut tx, chapter_id, user_id, path.as_deref()).await?;
			self.remove_from_queue(chapter_id, user_id).await;
			self.progress.lock().await.remove(&chapter_id);
			tx.commit().await?;
			self.cleanup_tmp(chapter_id).await;
			if let Some(path) = path && orphaned { let _ = remove_path(&product_path(&self.downloads_dir, &path)).await; }
			if let Some(state) = &state
				&& let Err(error) = crate::cache::publish_chapter(state, chapter_id).await
			{
				let message = error.message().to_string();
				tracing::warn!(chapter_id, "download deletion cache revision update failed: {message}");
			}
			return Ok(true);
		}
	}

	/// Nonfinished rows are not a reader source. Delete them in a short write
	/// transaction without waiting on a chapter lease that an active source call holds.
	/// Returns `None` only when the row became finished and needs the exclusive path.
	async fn delete_nonfinished_row(&self, chapter_id: i64, user_id: i64) -> ApiResult<Option<bool>> {
		let mut tx = crate::db::begin_write(&self.pool).await?;
		let row: Option<(String, Option<String>)> = sqlx::query_as(
			"SELECT status, path FROM download WHERE chapter_id = ? AND user_id = ?",
		)
		.bind(chapter_id).bind(user_id).fetch_optional(&mut *tx).await?;
		let Some((status, path)) = row else { tx.rollback().await?; return Ok(Some(false)); };
		if status == "finished" { tx.rollback().await?; return Ok(None); }
		let orphaned = Self::delete_row_in_transaction(&mut tx, chapter_id, user_id, path.as_deref()).await?;
		let active = status == "downloading";
		let mut recorded_path = if active && orphaned && path.is_some() {
			Some(self.cancelled_paths.lock().await)
		} else { None };
		if active {
			// Cancellation is observed after the in-flight source/page operation returns.
			// Do not wait for that operation's chapter read lease here.
			if let (Some(paths), Some(path)) = (&mut recorded_path, path.as_ref()) {
				paths.insert(chapter_id, path.clone());
			}
			self.mark_cancel(chapter_id).await;
		} else {
			self.cleanup_tmp(chapter_id).await;
			if let Some(path) = &path && orphaned {
				let _ = remove_path(&product_path(&self.downloads_dir, path)).await;
			}
		}
		self.remove_from_queue(chapter_id, user_id).await;
		self.progress.lock().await.remove(&chapter_id);
		if let Err(error) = tx.commit().await {
			if active { self.cancel.lock().await.remove(&chapter_id); }
			if let Some(paths) = &mut recorded_path { paths.remove(&chapter_id); }
			return Err(error.into());
		}
		drop(recorded_path);
		Ok(Some(true))
	}

	async fn delete_row_in_transaction(
		tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
		chapter_id: i64,
		user_id: i64,
		path: Option<&str>,
	) -> ApiResult<bool> {
		sqlx::query("DELETE FROM download WHERE chapter_id = ? AND user_id = ?")
			.bind(chapter_id).bind(user_id).execute(&mut **tx).await?;
		crate::store::progress::set_downloaded(tx, chapter_id, user_id, false).await?;
		if let Some(path) = path {
			let referenced: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM download WHERE path = ? LIMIT 1")
				.bind(path).fetch_optional(&mut **tx).await?;
			Ok(referenced.is_none())
		} else { Ok(false) }
	}

	pub async fn run(self: Arc<Self>) {
		// Keep a fallback poll besides notify, guarding against lost wakeups
		let mut poll = tokio::time::interval(std::time::Duration::from_secs(2));
		loop {
			self.dispatch().await;
			tokio::select! {
				_ = self.notify.notified() => {}
				_ = poll.tick() => {}
			}
		}
	}

	async fn dispatch(self: &Arc<Self>) {
		let Some(state) = self.state.upgrade() else { return };
		let concurrency = state.config.download_concurrency.max(1);
		let mut deferred = Vec::new();
		loop {
			let next = self.queue.lock().await.pop_front();
			let Some(entry) = next else { break };
			let row: Option<(String, i64)> = match sqlx::query_as(
				"SELECT d.status, m.source_id FROM download d
				 JOIN chapter c ON c.id = d.chapter_id JOIN manga m ON m.id = c.manga_id
				 WHERE d.chapter_id = ? AND d.user_id = ?",
			)
			.bind(entry.chapter_id)
			.bind(entry.user_id)
			.fetch_optional(&self.pool)
			.await
			{
				Ok(row) => row,
				Err(e) => {
					tracing::warn!(chapter_id = entry.chapter_id, "download dispatch query failed: {e}");
					deferred.push(entry);
					break;
				}
			};
			// The row may already be DELETEd; anything not queued is not redispatched
			let Some((status, source_id)) = row else { continue };
			if status != "queued" {
				continue;
			}
			{
				let mut active = self.active_sources.lock().await;
				if active.contains(&source_id) || active.len() >= concurrency {
					deferred.push(entry);
					continue;
				}
				active.insert(source_id);
			}
			let manager = self.clone();
			let chapter_id = entry.chapter_id;
			tokio::spawn(async move {
				let worker = manager.clone();
				// Cleanup must run even if the inner task panics, otherwise the source holds its active slot forever
				let inner =
					tokio::spawn(async move { worker.run_chapter(entry.chapter_id, entry.user_id, source_id).await });
				let _ = inner.await;
				manager.cleanup_cancelled_artifact(chapter_id).await;
				manager.cancel.lock().await.remove(&chapter_id);
				// The row now records the path (or the attempt failed), so the in-memory claim is no longer needed
				manager.claimed_paths.lock().await.retain(|_, owner| *owner != chapter_id);
				manager.active_sources.lock().await.remove(&source_id);
				manager.notify.notify_one();
			});
		}
		if !deferred.is_empty() {
			let mut queue = self.queue.lock().await;
			for entry in deferred {
				queue.push_back(entry);
			}
		}
	}

	async fn handle_chapter_error(
		self: &Arc<Self>,
		chapter_id: i64,
		user_id: i64,
		attempt_id: i64,
		message: &str,
	) -> Option<u64> {
		let retries = match sqlx::query_scalar::<_, i64>(
			"SELECT retries FROM download
			 WHERE chapter_id = ? AND user_id = ? AND status = 'downloading' AND updated_at = ?",
		)
		.bind(chapter_id)
		.bind(user_id)
		.bind(attempt_id)
		.fetch_optional(&self.pool)
		.await
		{
			Ok(Some(retries)) => retries,
			Ok(None) => {
				self.cleanup_attempt(chapter_id, None).await;
				return None;
			}
			Err(e) => {
				tracing::warn!(chapter_id, "download retry read failed: {e}");
				self.cleanup_attempt(chapter_id, None).await;
				return None;
			}
		};
		self.apply_chapter_error(chapter_id, user_id, attempt_id, retries, message).await
	}

	async fn apply_chapter_error(
		self: &Arc<Self>,
		chapter_id: i64,
		user_id: i64,
		attempt_id: i64,
		retries: i64,
		message: &str,
	) -> Option<u64> {
		if retries >= MAX_CHAPTER_RETRIES as i64 {
			let (downloaded, total) = self.progress.lock().await.get(&chapter_id).copied().unwrap_or((0, 0));
			let result = sqlx::query(
				"UPDATE download SET status = 'error', error = ?, updated_at = ?
				 WHERE chapter_id = ? AND user_id = ? AND status = 'downloading' AND updated_at = ?",
			)
			.bind(message)
			.bind(unix_now())
			.bind(chapter_id)
			.bind(user_id)
			.bind(attempt_id)
			.execute(&self.pool)
			.await;
			match result {
				Ok(done) if done.rows_affected() == 1 => {
					self.progress.lock().await.remove(&chapter_id);
					let error = aidoku_wasm::log_safe_text(message);
					tracing::warn!(chapter_id, retries, downloaded, total, error = error.as_str(), "download failed");
				}
				Ok(_) => {
					self.cleanup_attempt(chapter_id, None).await;
				}
				Err(e) => {
					tracing::warn!(chapter_id, "download error update failed: {e}");
					self.cleanup_attempt(chapter_id, None).await;
				}
			}
			return None;
		}
		let result = sqlx::query(
			"UPDATE download SET retries = retries + 1, error = ?, updated_at = ?
			 WHERE chapter_id = ? AND user_id = ? AND status = 'downloading' AND updated_at = ?",
		)
		.bind(message)
		.bind(unix_now())
		.bind(chapter_id)
		.bind(user_id)
		.bind(attempt_id)
		.execute(&self.pool)
		.await;
		match result {
			Ok(done) if done.rows_affected() == 1 => {
				let delay = 1u64 << (retries + 1);
				let error = aidoku_wasm::log_safe_text(message);
				tracing::warn!(
					chapter_id,
					retry = retries + 1,
					delay_secs = delay,
					error = error.as_str(),
					"download retry scheduled"
				);
				Some(delay)
			}
			Ok(_) => {
				self.cleanup_attempt(chapter_id, None).await;
				None
			}
			Err(e) => {
				tracing::warn!(chapter_id, "download retry update failed: {e}");
				self.cleanup_attempt(chapter_id, None).await;
				None
			}
		}
	}

	async fn run_chapter(self: &Arc<Self>, chapter_id: i64, user_id: i64, source_id: i64) {
		if self.cancel.lock().await.remove(&chapter_id) {
			self.cleanup_tmp(chapter_id).await;
			return;
		}
		// While queued, an earlier download may have finished the same chapter: reuse the artifact instead of repackaging
		if let Some(path) = self.shared_artifact(chapter_id).await {
			self.settle_finished(chapter_id, user_id, &path).await;
			return;
		}
		let marked = sqlx::query(
			"UPDATE download SET status = 'downloading', updated_at = ? WHERE chapter_id = ? AND user_id = ?",
		)
		.bind(unix_now())
		.bind(chapter_id)
		.bind(user_id)
		.execute(&self.pool)
		.await;
		match marked {
			Ok(done) if done.rows_affected() == 0 => return,
			Err(e) => {
				tracing::warn!(chapter_id, "download status update failed: {e}");
				return;
			}
			_ => {}
		}
		let started = std::time::Instant::now();
		tracing::info!(chapter_id, source_id, "download started");
		let mut attempt = 0u32;
		loop {
			if self.cancel.lock().await.remove(&chapter_id) {
				self.cleanup_attempt(chapter_id, None).await;
				return;
			}
			let attempt_id = match sqlx::query_scalar::<_, i64>(
				"SELECT updated_at FROM download WHERE chapter_id = ? AND user_id = ? AND status = 'downloading'",
			)
			.bind(chapter_id)
			.bind(user_id)
			.fetch_optional(&self.pool)
			.await
			{
				Ok(Some(id)) => id,
				Ok(None) => {
					self.cleanup_attempt(chapter_id, None).await;
					return;
				}
				Err(e) => {
					tracing::warn!(chapter_id, "download attempt read failed: {e}");
					self.cleanup_attempt(chapter_id, None).await;
					return;
				}
			};
			attempt += 1;
			match self.try_chapter(chapter_id, source_id).await {
				Ok((total, path)) => {
					if self.cancel.lock().await.remove(&chapter_id) {
						self.cleanup_attempt(chapter_id, Some(&path)).await;
						return;
					}
					let finished = persist_finished(
						&self.pool,
						chapter_id,
						user_id,
						&path,
						FinishMode::Update(attempt_id),
					)
					.await;
					match finished {
						Ok(true) => {
							self.progress.lock().await.remove(&chapter_id);
							tracing::info!(
								chapter_id,
								source_id,
								pages = total,
								attempt,
								dur_ms = started.elapsed().as_millis() as u64,
								path = %path,
								"download finished"
							);
							self.cleanup_page_cache_after_finish(chapter_id).await;
							self.cleanup_tmp(chapter_id).await;
						}
						Ok(false) => self.cleanup_attempt(chapter_id, Some(&path)).await,
						Err(e) => {
							tracing::warn!(chapter_id, "download finish update failed: {}", e.message());
							self.progress.lock().await.remove(&chapter_id);
							self.cleanup_tmp(chapter_id).await;
						}
					}
					return;
				}
				Err(message) => {
					if self.cancel.lock().await.remove(&chapter_id) {
						self.cleanup_attempt(chapter_id, None).await;
						return;
					}
					let Some(delay) = self.handle_chapter_error(chapter_id, user_id, attempt_id, &message).await
					else {
						return;
					};
					tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
				}
			}
		}
	}

	/// Claims the artifact path for chapter_id unless another chapter holds it, in a finished or
	/// in-flight download; `force` claims regardless (the chapter-id-suffixed fallback cannot belong to anyone else)
	async fn claim_path(&self, chapter_id: i64, path: &str, force: bool) -> Result<bool, String> {
		let mut claimed = self.claimed_paths.lock().await;
		if !force {
			if claimed.get(path).is_some_and(|owner| *owner != chapter_id) {
				return Ok(false);
			}
			let taken = sqlx::query_scalar::<_, i64>("SELECT 1 FROM download WHERE path = ? AND chapter_id <> ? LIMIT 1")
				.bind(path)
				.bind(chapter_id)
				.fetch_optional(&self.pool)
				.await
				.map_err(|e| format!("check artifact path: {e}"))?;
			if taken.is_some() {
				return Ok(false);
			}
		}
		claimed.insert(path.to_string(), chapter_id);
		Ok(true)
	}

	/// A single chapter-download attempt: pages accumulate in the tmp dir and get packaged; the caller counts retries on error
	async fn try_chapter(
		self: &Arc<Self>,
		chapter_id: i64,
		source_id: i64,
	) -> Result<(i64, String), String> {
		let state = self
			.state
			.upgrade()
			.ok_or_else(|| "server is shutting down".to_string())?;
		let _cache_lease = state.chapter_cache_gate.read().await;
		let cache_lock = state.chapter_cache_lock(chapter_id).await;
		let chapter_cache = cache_lock.read().await;
		let chapter = chapter_row(&self.pool, chapter_id)
			.await
			.map_err(|e| format!("load chapter: {e:?}"))?;
		let manga = manga_row(&self.pool, chapter.manga_id)
			.await
			.map_err(|e| format!("load manga: {e:?}"))?;
		let source: Option<(String, String)> =
			sqlx::query_as("SELECT key, name FROM source WHERE id = ?")
				.bind(source_id)
				.fetch_optional(&self.pool)
				.await
				.map_err(|e| format!("load source: {e:?}"))?;
		let Some((source_key, source_name)) = source else {
			return Err("source not found".into());
		};
		let mut pages = crate::source::load_pages_under_lease(&state, chapter_id, false)
			.await
			.map_err(|e| format!("load pages: {e:?}"))?;
		let stale_materialized = crate::source::has_missing_materialized_page(&state, chapter_id, &pages)
			.await.map_err(|e| format!("check materialized pages: {e:?}"))?;
		let _chapter_cache = if stale_materialized {
			drop(chapter_cache);
			let chapter_write = cache_lock.write().await;
			pages = crate::source::load_pages_under_lease(&state, chapter_id, false)
				.await.map_err(|e| format!("reload pages: {e:?}"))?;
			if crate::source::has_missing_materialized_page(&state, chapter_id, &pages)
				.await.map_err(|e| format!("check materialized pages: {e:?}"))? {
				crate::source::load_pages_under_lease(&state, chapter_id, true)
					.await.map_err(|e| format!("refresh pages: {e:?}"))?;
			}
			let chapter_read = tokio::sync::RwLockWriteGuard::downgrade(chapter_write);
			pages = crate::source::load_pages_under_lease(&state, chapter_id, false)
				.await.map_err(|e| format!("reload refreshed pages: {e:?}"))?;
			chapter_read
		} else { chapter_cache };
		let total = pages.len() as i64;
		self.progress.lock().await.insert(chapter_id, (0, total));
		let tmp_dir = self.downloads_dir.join(".tmp").join(chapter_id.to_string());
		// A rerun first clears leftovers from the previous round
		let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
		tokio::fs::create_dir_all(&tmp_dir)
			.await
			.map_err(|e| format!("create tmp dir: {e}"))?;

		type PageTaskResult = Result<(usize, String, Option<PageDimensionUpdate>), String>;
		let mut files: Vec<Option<String>> = vec![None; pages.len()];
		let mut dimension_updates = Vec::new();
		let mut tasks: JoinSet<PageTaskResult> = JoinSet::new();
		let mut next = 0usize;
		let mut done = 0i64;
		while done < total {
			while tasks.len() < PAGE_CONCURRENCY && next < pages.len() {
				let position = next;
				let page = pages[next].clone();
				next += 1;
				let state = state.clone();
				let tmp_dir = tmp_dir.clone();
				tasks.spawn(async move {
					let (name, update) = fetch_page(&state, source_id, chapter_id, &tmp_dir, &page).await?;
					Ok((position, name, update))
				});
			}
			match tasks.join_next().await {
				Some(Ok(Ok((position, name, update)))) => {
					files[position] = Some(name);
					if let Some(update) = update {
						dimension_updates.push(update);
					}
					done += 1;
					self.progress.lock().await.insert(chapter_id, (done, total));
				}
				Some(Ok(Err(e))) => {
					tasks.abort_all();
					return Err(e);
				}
				Some(Err(e)) => {
					tasks.abort_all();
					return Err(format!("page task failed: {e}"));
				}
				None => break,
			}
			if self.cancel.lock().await.contains(&chapter_id) {
				tasks.abort_all();
				return Err("download cancelled".into());
			}
		}

		let comic_info = comic_info_xml(&source_key, &manga, &chapter, total);
		let rel_dir = format!("{}/{}", sanitize(&source_name), sanitize(&manga.title));
		let chapter_name = chapter_display(&chapter);
		let base = sanitize(&chapter_name);
		let mut rel_path = format!("{rel_dir}/{base}.cbz");
		// The prefix makes a same-manga clash unlikely, but a same-titled manga (or a source that
		// reorders its list between index and download) can still map here; the chapter id keeps this one from overwriting it
		if !self.claim_path(chapter_id, &rel_path, false).await? {
			rel_path = format!("{rel_dir}/{base} [{chapter_id}].cbz");
			self.claim_path(chapter_id, &rel_path, true).await?;
		}
		package(&self.downloads_dir, &tmp_dir, &rel_path, &files, &comic_info).await?;
		persist_page_dimensions(&self.pool, chapter_id, &dimension_updates)
			.await
			.map_err(|e| format!("store page dimensions: {e:?}"))?;
		Ok((total, rel_path))
	}
}

/// Fetches one page into the tmp dir; dimension updates stay in memory until the artifact is packaged.
/// Dimensions are measured from the written file with a 64 KiB head read, falling back to a full read only when necessary.
async fn fetch_page(
	state: &Arc<AppState>,
	source_id: i64,
	chapter_id: i64,
	tmp_dir: &Path,
	page: &PageRow,
) -> Result<(String, Option<PageDimensionUpdate>), String> {
	let idx = page.idx;
	let stored: Value =
		serde_json::from_str(&page.content).map_err(|e| format!("parse page {idx}: {e}"))?;
	let content = stored.get("content").cloned().unwrap_or(Value::Null);
	let is_text = content.get("Text").is_some();
	let (bytes, ext) = page_bytes(state, source_id, chapter_id, &content)
		.await
		.map_err(|e| format!("page {idx}: {e}"))?;
	let name = format!("{idx:03}.{ext}");
	let path = tmp_dir.join(&name);
	tokio::fs::write(&path, &bytes)
		.await
		.map_err(|e| format!("write page {idx}: {e}"))?;
	let update = if is_text {
		None
	} else {
		let head = read_page_file_head(&path, DIMENSION_HEAD_BYTES).await;
		let path = path.clone();
		let dims = measure_with_fallback(head, || async { read_page_file_full(&path).await }).await;
		dims.map(|d| PageDimensionUpdate::new(page, d))
	};
	Ok((name, update))
}

async fn read_page_file_head(path: &Path, head_bytes: usize) -> crate::error::ApiResult<Vec<u8>> {
	let file = tokio::fs::File::open(path)
		.await
		.map_err(|e| crate::error::ApiError::internal(format!("open downloaded page for dimension head read: {e}")))?;
	let mut buf = Vec::with_capacity(head_bytes);
	tokio::io::AsyncReadExt::read_to_end(&mut file.take(head_bytes as u64), &mut buf)
		.await
		.map_err(|e| crate::error::ApiError::internal(format!("read downloaded page head: {e}")))?;
	Ok(buf)
}

async fn read_page_file_full(path: &Path) -> crate::error::ApiResult<Vec<u8>> {
	tokio::fs::read(path)
		.await
		.map_err(|e| crate::error::ApiError::internal(format!("read downloaded page for dimension fallback: {e}")))
}

async fn page_bytes(
	state: &Arc<AppState>,
	source_id: i64,
	chapter_id: i64,
	content: &Value,
) -> Result<(Vec<u8>, String), String> {
	if let Some(text) = content.get("Text").and_then(Value::as_str) {
		return Ok((text.as_bytes().to_vec(), "txt".into()));
	}
	if let Some(name) = content.get("Image").and_then(Value::as_str) {
		let bytes = crate::source::page_image_blob(state, chapter_id, name)
			.await
			.map_err(|e| format!("{e:?}"))?;
		return Ok((bytes, "png".into()));
	}
	let (bytes, mime) = crate::source::fetch_page(state, source_id, content).await.map_err(|e| format!("{e:?}"))?;
	Ok((bytes, ext_for_mime(&mime).to_string()))
}

fn ext_for_mime(mime: &str) -> &'static str {
	let mime = mime
		.split(';')
		.next()
		.unwrap_or_default()
		.trim()
		.to_ascii_lowercase();
	match mime.as_str() {
		"image/jpeg" => "jpg",
		"image/png" => "png",
		"image/webp" => "webp",
		"image/gif" => "gif",
		"image/bmp" => "bmp",
		"image/avif" => "avif",
		_ => "bin",
	}
}

/// Writes the artifact to disk: the cbz is packed in tmp first then renamed into place (atomic replace)
async fn package(
	downloads_dir: &Path,
	tmp_dir: &Path,
	rel_path: &str,
	files: &[Option<String>],
	comic_info: &str,
) -> Result<(), String> {
	let target = downloads_dir.join(rel_path);
	if let Some(parent) = target.parent() {
		tokio::fs::create_dir_all(parent)
			.await
			.map_err(|e| format!("create target dir: {e}"))?;
	}
	let names: Vec<String> = files
		.iter()
		.enumerate()
		.map(|(position, name)| {
			name.clone()
				.ok_or_else(|| format!("missing page file at {position}"))
		})
		.collect::<Result<_, _>>()?;
	let tmp_dir = tmp_dir.to_path_buf();
	let tmp_cbz = tmp_dir.join("out.cbz");
	let cbz_src = tmp_cbz.clone();
	let comic_info = comic_info.to_string();
	tokio::task::spawn_blocking(move || write_cbz(&tmp_dir, &cbz_src, &names, &comic_info))
		.await
		.map_err(|e| format!("packaging task failed: {e}"))??;
	tokio::fs::rename(&tmp_cbz, &target)
		.await
		.map_err(|e| format!("move cbz into place: {e}"))?;
	Ok(())
}

/// Resolution convention for a download row's path: absolute paths as-is (moved artifacts), relative paths joined under downloads_dir
pub fn product_path(downloads_dir: &Path, path: &str) -> PathBuf {
	let stored = Path::new(path);
	if stored.is_absolute() {
		stored.to_path_buf()
	} else {
		downloads_dir.join(stored)
	}
}

/// A chapter's finished download artifact, a cbz: its resolved on-disk path.
pub struct DownloadProduct {
	pub path: PathBuf,
}

/// Resolves a chapter's finished download product. Returns None when there is no finished row,
/// the stored path is missing, or the artifact is no longer on disk (moved away or deleted);
/// callers fall back to the page cache/source path in that case.
async fn finished_product(state: &Arc<AppState>, chapter_id: i64) -> ApiResult<Option<DownloadProduct>> {
	let row: Option<(Option<String>,)> = sqlx::query_as(
		"SELECT path FROM download WHERE chapter_id = ? AND user_id = ? AND status = 'finished'",
	)
	.bind(chapter_id)
	.bind(crate::USER_ID)
	.fetch_optional(&state.pool)
	.await?;
	let Some((Some(path),)) = row else {
		return Ok(None);
	};
	let path = product_path(&state.config.downloads_dir, &path);
	let meta = match tokio::fs::metadata(&path).await {
		Ok(meta) => meta,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
		Err(error) => return Err(ApiError::internal(format!("inspect finished download artifact: {error}"))),
	};
	if !meta.is_file() {
		return Ok(None);
	}
	Ok(Some(DownloadProduct { path }))
}

/// Sort key for a product's page files: the downloader writes {idx:03}.{ext}, so the leading
/// number is the page position; files without a numeric prefix sort after the numbered ones.
fn product_entry_key(entry: &str) -> (u64, String) {
	let digits = entry.bytes().take_while(|b| b.is_ascii_digit()).count();
	let number = if digits > 0 {
		entry[..digits].parse().unwrap_or(u64::MAX)
	} else {
		u64::MAX
	};
	(number, entry.to_string())
}

/// Page file names inside a finished product in reading order (position == reader page index),
/// ComicInfo.xml excluded. None when the chapter has no usable finished product.
pub async fn product_entries(state: &Arc<AppState>, chapter_id: i64) -> ApiResult<Option<Vec<String>>> {
	let Some(product) = finished_product(state, chapter_id).await? else {
		return Ok(None);
	};
	Ok(Some(product_entry_names(state, &product).await?))
}

async fn product_entry_names(state: &Arc<AppState>, product: &DownloadProduct) -> ApiResult<Vec<String>> {
	// CBZ handles go through the shared ZipCache: reopening an archive re-reads the whole
	// central directory, which would cost one full read per page request.
	let zip = state.local_zip.clone();
	let path = product.path.clone();
	let names = tokio::task::spawn_blocking(move || zip.entry_names(&path))
		.await
		.map_err(|e| ApiError::internal(format!("read product archive task failed: {e}")))?
		.map_err(|e| ApiError::internal(format!("read product archive: {e}")))?;
	let mut entries: Vec<String> = names.into_iter().filter(|name| name != "ComicInfo.xml").collect();
	entries.sort_by_key(|entry| product_entry_key(entry));
	Ok(entries)
}

/// Reads one named entry's bytes from the finished product. The entry must be a single file
/// component; entries always come from `product_entries`, never from client input.
pub async fn read_product_entry(state: &Arc<AppState>, chapter_id: i64, entry: &str) -> ApiResult<Option<Vec<u8>>> {
	if entry.is_empty()
		|| entry == "." || entry == ".."
		|| entry.bytes().any(|b| matches!(b, b'/' | b'\\' | b':'))
	{
		return Err(ApiError::bad_request("invalid product entry"));
	}
	let Some(product) = finished_product(state, chapter_id).await? else {
		return Ok(None);
	};
	read_product_entry_from(state, &product, entry).await
}

async fn read_product_entry_from(
	state: &Arc<AppState>,
	product: &DownloadProduct,
	entry: &str,
) -> ApiResult<Option<Vec<u8>>> {
	let zip = state.local_zip.clone();
	let path = product.path.clone();
	let entry = entry.to_string();
	let result = tokio::task::spawn_blocking(move || zip.read_entry(&path, &entry, crate::internal::local::PAGE_MAX))
		.await
		.map_err(|e| ApiError::internal(format!("read product entry task failed: {e}")))?;
	match result {
		Ok(bytes) => Ok(Some(bytes)),
		Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
		Err(e) => Err(ApiError::from(sqlx::Error::Io(e))),
	}
}

/// Reads the page at `index` from the finished product: (bytes, entry name).
/// None when there is no usable product, the index is out of range, or the entry vanished.
pub async fn read_product_page(
	state: &Arc<AppState>,
	chapter_id: i64,
	index: usize,
) -> ApiResult<Option<(Vec<u8>, String)>> {
	let Some(product) = finished_product(state, chapter_id).await? else {
		return Ok(None);
	};
	let entries = product_entry_names(state, &product).await?;
	let Some(entry) = entries.get(index).cloned() else {
		return Ok(None);
	};
	match read_product_entry_from(state, &product, &entry).await? {
		Some(bytes) => Ok(Some((bytes, entry))),
		None => Ok(None),
	}
}

/// True when a product page file is a text page (the downloader stores Text pages as {idx:03}.txt).
pub fn is_text_entry(entry: &str) -> bool {
	entry
		.rsplit('.')
		.next()
		.map(|ext| ext.eq_ignore_ascii_case("txt"))
		.unwrap_or(false)
}

/// Synthesizes page rows for a downloaded chapter from its finished product with no source access,
/// so the page list stays readable when the source is unreachable. Text entries are inlined from
/// the product; image entries carry the `{"Downloaded": <entry>}` marker that `api/page.rs`
/// resolves against the product. Dimensions from existing page rows are reused when present.
/// Nothing is written to the page table: the rows are derived live, so a deleted product falls
/// back to the page cache/source path automatically.
pub async fn pages_from_product(state: &Arc<AppState>, chapter_id: i64) -> ApiResult<Option<Vec<PageRow>>> {
	let Some(entries) = product_entries(state, chapter_id).await? else {
		return Ok(None);
	};
	let dims: Vec<(i64, Option<i64>, Option<i64>)> =
		sqlx::query_as("SELECT idx, width, height FROM page WHERE chapter_id = ?")
			.bind(chapter_id)
			.fetch_all(&state.pool)
			.await?;
	let dims: HashMap<i64, (Option<i64>, Option<i64>)> = dims
		.into_iter()
		.map(|(idx, width, height)| (idx, (width, height)))
		.collect();
	let mut rows = Vec::with_capacity(entries.len());
	for (idx, entry) in entries.iter().enumerate() {
		let content = if is_text_entry(entry) {
			match read_product_entry(state, chapter_id, entry).await? {
				Some(bytes) => serde_json::json!({ "Text": String::from_utf8_lossy(&bytes).into_owned() }),
				None => serde_json::json!({ "Downloaded": entry }),
			}
		} else {
			serde_json::json!({ "Downloaded": entry })
		};
		let (width, height) = dims.get(&(idx as i64)).copied().unwrap_or((None, None));
		// Keep the same wire shape as cached page rows: content plus the required page-list
		// fields. Product pages have no thumbnail or description, matching the local-source rows.
		rows.push(PageRow {
			idx: idx as i64,
			content: serde_json::to_string(&serde_json::json!({
				"content": content,
				"thumbnail": null,
				"hasDescription": false,
				"description": null,
			}))
			.map_err(|e| ApiError::internal(format!("serialize product page: {e}")))?,
			width,
			height,
			dimensions_checked: false,
		});
	}
	Ok(Some(rows))
}

/// Removes an artifact; already missing (mount dropped/manually cleaned) counts as deleted
async fn remove_path(path: &Path) -> Result<(), String> {
	let result = if path.is_dir() {
		tokio::fs::remove_dir_all(path).await
	} else {
		tokio::fs::remove_file(path).await
	};
	match result {
		Ok(()) => Ok(()),
		Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
		Err(e) => Err(format!("remove {}: {e}", path.display())),
	}
}

fn write_cbz(
	tmp_dir: &Path,
	target: &Path,
	files: &[String],
	comic_info: &str,
) -> Result<(), String> {
	use std::io::Write;
	// A fixed timestamp keeps redownloads of the same chapter byte-reproducible
	let options = zip::write::SimpleFileOptions::default()
		.compression_method(zip::CompressionMethod::Deflated)
		.last_modified_time(
			zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).expect("dos epoch is valid"),
		);
	let file = std::fs::File::create(target).map_err(|e| format!("create cbz: {e}"))?;
	let mut archive = zip::ZipWriter::new(file);
	archive
		.start_file("ComicInfo.xml", options)
		.map_err(|e| format!("cbz entry: {e}"))?;
	archive
		.write_all(comic_info.as_bytes())
		.map_err(|e| format!("cbz write: {e}"))?;
	for name in files {
		let data = std::fs::read(tmp_dir.join(name)).map_err(|e| format!("read page {name}: {e}"))?;
		archive
			.start_file(name, options)
			.map_err(|e| format!("cbz entry: {e}"))?;
		archive
			.write_all(&data)
			.map_err(|e| format!("cbz write: {e}"))?;
	}
	archive.finish().map_err(|e| format!("finish cbz: {e}"))?;
	Ok(())
}

fn comic_info_xml(source_key: &str, manga: &MangaRow, chapter: &ChapterRow, page_count: i64) -> String {
	let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ComicInfo>");
	let title = xml_escape(&manga.title);
	xml.push_str(&format!("<Manga>{title}</Manga><Series>{title}</Series>"));
	if let Some(number) = chapter.number {
		xml.push_str(&format!("<Number>{number}</Number>"));
	}
	if let Some(title) = &chapter.title {
		xml.push_str(&format!("<Title>{}</Title>", xml_escape(title)));
	}
	if !manga.authors.0.is_empty() {
		xml.push_str(&format!("<Writer>{}</Writer>", xml_escape(&manga.authors.0.join(", "))));
	}
	if !manga.artists.0.is_empty() {
		xml.push_str(&format!(
			"<Penciller>{}</Penciller>",
			xml_escape(&manga.artists.0.join(", "))
		));
	}
	if !manga.tags.0.is_empty() {
		xml.push_str(&format!("<Genre>{}</Genre>", xml_escape(&manga.tags.0.join(", "))));
	}
	if let Some(url) = &manga.url {
		xml.push_str(&format!("<Web>{}</Web>", xml_escape(url)));
	}
	if let Some(description) = &manga.description {
		xml.push_str(&format!("<Summary>{}</Summary>", xml_escape(description)));
	}
	// Notes embeds JSON so a read-back can restore the binding (borrowed from Aidoku's AIDOKUDATA)
	let notes = serde_json::json!({
		"sourceKey": source_key,
		"mangaKey": manga.key,
		"chapterKey": chapter.key,
	});
	xml.push_str(&format!("<Notes>!SUMIDOKUDATA{}</Notes>", xml_escape(&notes.to_string())));
	xml.push_str(&format!("<PageCount>{page_count}</PageCount></ComicInfo>"));
	xml
}

fn xml_escape(text: &str) -> String {
	text.replace('&', "&amp;")
		.replace('<', "&lt;")
		.replace('>', "&gt;")
}

/// Artifact chapter name: a zero-padded `source_order` prefix, then volume, number and title as far
/// as there are any — sources use 0 as a no-number sentinel. Files sort in source reading order and
/// same-numbered chapters from different groups stay distinguishable
fn chapter_display(chapter: &ChapterRow) -> String {
	let mut parts: Vec<String> = Vec::new();
	if let Some(volume) = chapter.volume {
		parts.push(format!("Volume {volume}"));
	}
	if let Some(number) = chapter.number.filter(|n| n.is_finite() && *n != 0.0) {
		parts.push(format!("Chapter {number}"));
	}
	if let Some(title) = chapter.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
		parts.push(title.to_string());
	}
	let name = if parts.is_empty() { "Chapter".to_string() } else { parts.join(", ") };
	format!("{:04} - {name}", chapter.source_order)
}

/// File-name sanitizing: strips path-illegal characters, collapses whitespace, trims leading/trailing spaces and dots
pub fn sanitize(name: &str) -> String {
	let mut out = String::with_capacity(name.len());
	let mut last_whitespace = false;
	for c in name.chars() {
		if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
			continue;
		}
		if c.is_whitespace() {
			if !last_whitespace {
				out.push(' ');
			}
			last_whitespace = true;
		} else {
			out.push(c);
			last_whitespace = false;
		}
	}
	let trimmed = out.trim_matches(|c| c == ' ' || c == '.');
	// A name has room for 255 bytes in all, with a number before it and an ending after
	let short: String = trimmed.chars().take(80).collect();
	let short = short[..short.floor_char_boundary(200)].trim_end_matches([' ', '.']);
	let stem = short.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
	let port = |name: &str| stem.strip_prefix(name).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
	if short.is_empty() {
		"_".into()
	} else if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || port("COM") || port("LPT") {
		// Windows' own names for its devices, whatever comes after the dot
		format!("_{short}")
	} else {
		short.to_string()
	}
}

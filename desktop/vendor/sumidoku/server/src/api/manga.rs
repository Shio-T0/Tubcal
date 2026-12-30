//! A manga of a source: the first look at it, its details, its chapters and their pages.

use super::f32_json;
use crate::error::{ApiError, ApiResult};
use crate::model::{ChapterRow, MangaRow, chapter_from_row, manga_from_row};
use crate::source::{chapter_row, manga_row, reconcile_chapters, source_is_local, upsert_manga};
use crate::state::AppState;
use aidoku::Manga;
use axum::extract::{Path, Query, State};
use axum::response::Json;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterMangaRequest {
	pub source_id: i64,
	pub manga_key: String,
	/// What a list said of it. The source gets it with the question, so that what it doesn't say
	/// again (typically the cover) isn't lost
	pub manga: Option<Manga>,
}

pub async fn register_manga(
	State(state): State<Arc<AppState>>,
	Json(body): Json<RegisterMangaRequest>,
) -> ApiResult<Json<Value>> {
	if body.manga_key.is_empty() {
		return Err(ApiError::bad_request("mangaKey must not be empty"));
	}
	super::sources::source_row(&state, body.source_id).await?;
	let manga_id = find_or_register_manga(
		&state,
		body.source_id,
		Manga { key: body.manga_key, ..body.manga.unwrap_or_default() },
	)
	.await?;
	Ok(Json(json!({ "id": manga_id })))
}

/// When (source, key) already has a manga row, hit it directly; otherwise fetch details + chapters from the source and register
async fn find_or_register_manga(state: &Arc<AppState>, source_id: i64, initial: Manga) -> ApiResult<i64> {
	let key = initial.key.clone();
	let local = source_is_local(&state.pool, source_id).await?;
	let existing: Option<(i64, bool)> =
		sqlx::query_as("SELECT id, initialized FROM manga WHERE source_id = ? AND key = ?")
			.bind(source_id)
			.bind(&key)
			.fetch_optional(&state.pool)
			.await?;
	if let Some((id, initialized)) = existing {
		// An indexed-but-unanalyzed local row opens cheap: the metadata chain belongs to the background
		// analysis pass, so opening one just kicks that pass at manual priority (the per-instance dedup
		// id makes repeated opens free)
		if !initialized
			&& local
			&& let Err(e) = state
				.tasks()
				.enqueue(
					&format!("{}:{source_id}", crate::internal::local::scan::KIND_ANALYZE),
					crate::internal::local::scan::KIND_ANALYZE,
					Some(source_id),
					json!({}),
					crate::task::PRIORITY_MANUAL,
				)
				.await
		{
			tracing::warn!(source_id, "enqueue analysis on open failed: {}", e.message());
		}
		return Ok(id);
	}
	// The local arm registers a never-indexed manga through the full manga_update chain (its first analysis,
	// synchronous so the detail page opens complete); indexed rows never reach here — the existing-hit fast
	// path above already returned, and refreshes of persisted rows are entry-level scans
	if local {
		let update = crate::internal::local::manga_update(
			&state.local_dirs(source_id).await?,
			&state.local_zip,
			&key,
			&state.local_exclusions(source_id).await?,
		)
		.await?;
		let chapters = update.manga.chapters.clone().unwrap_or_default();
		let mut conn = crate::db::begin_write(&state.pool).await?;
		let manga_id = upsert_manga(&mut conn, source_id, &update.manga, true, true, true).await?;
		crate::source::reconcile_chapters_detailed(&mut conn, manga_id, &chapters, &update.protected, true).await?;
		crate::internal::local::store_epub_divina(&mut conn, manga_id, &chapters, &update.epub_divina).await?;
		crate::internal::local::store_chapter_metadata(&mut conn, manga_id, &update.chapter_meta).await?;
		conn.commit().await?;
		return Ok(manga_id);
	}
	let handle = state.get_handle(source_id).await?;
	let updated = handle.get_manga_update(initial, true, true).await?;
	let mut conn = crate::db::begin_write(&state.pool).await?;
	let manga_id = upsert_manga(&mut conn, source_id, &updated, true, true, true).await?;
	reconcile_chapters(&mut conn, manga_id, &updated.chapters.clone().unwrap_or_default()).await?;
	conn.commit().await?;
	Ok(manga_id)
}

#[derive(Debug, Deserialize)]
pub struct RefreshQuery {
	pub refresh: Option<bool>,
}

fn manga_json(row: &MangaRow) -> ApiResult<Value> {
	let mut value = serde_json::to_value(manga_from_row(row))?;
	let object = value
		.as_object_mut()
		.ok_or_else(|| ApiError::bad_request("unexpected manga shape"))?;
	object.insert("id".into(), json!(row.id));
	object.insert("sourceId".into(), json!(row.source_id));
	Ok(value)
}

pub async fn get_manga(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
	Query(query): Query<RefreshQuery>,
) -> ApiResult<Json<Value>> {
	let mut row = manga_row(&state.pool, id).await?;
	if query.refresh == Some(true) {
		// Local-source refresh = entry-level rescan (enumeration only): chapter changes reconcile here,
		// embedded metadata belongs to the analysis pass the rescan kicks
		if source_is_local(&state.pool, row.source_id).await? {
			crate::internal::local::scan::scan_manga_entry(&state, row.source_id, &row.key).await?;
		} else {
			let handle = state.get_handle(row.source_id).await?;
			let updated = handle.get_manga_update(manga_from_row(&row), true, false).await?;
			let mut conn = crate::db::begin_write(&state.pool).await?;
			upsert_manga(&mut conn, row.source_id, &updated, true, true, false).await?;
			conn.commit().await?;
		}
		row = manga_row(&state.pool, id).await?;
	}
	Ok(Json(manga_json(&row)?))
}

/// The chapters, the oldest first: sources list the newest first
pub async fn get_chapters(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
	Query(query): Query<RefreshQuery>,
) -> ApiResult<Json<Value>> {
	let manga = manga_row(&state.pool, id).await?;
	if query.refresh == Some(true) {
		// Local-source refresh = entry-level rescan (enumeration only): chapter entries that fail to read go
		// into the reconcile protection set, not treated as vanished-and-trashed; metadata/page analysis is
		// the background pass the rescan kicks
		if source_is_local(&state.pool, manga.source_id).await? {
			crate::internal::local::scan::scan_manga_entry(&state, manga.source_id, &manga.key).await?;
			let mut write = crate::db::begin_write(&state.pool).await?;
			crate::store::manga::set_chapters_fetched_at(&mut write, id, crate::model::unix_now()).await?;
			write.commit().await?;
		} else {
			let handle = state.get_handle(manga.source_id).await?;
			let updated = handle.get_manga_update(manga_from_row(&manga), false, true).await?;
			let mut conn = crate::db::begin_write(&state.pool).await?;
			reconcile_chapters(&mut conn, id, &updated.chapters.clone().unwrap_or_default()).await?;
			crate::store::manga::set_chapters_fetched_at(&mut conn, id, crate::model::unix_now()).await?;
			conn.commit().await?;
		}
	}
	Ok(Json(chapters_json(&state, id).await?))
}

fn chapter_json(row: &ChapterRow, downloaded: bool) -> ApiResult<Value> {
	let mut value = serde_json::to_value(chapter_from_row(row))?;
	let object = value
		.as_object_mut()
		.ok_or_else(|| ApiError::bad_request("unexpected chapter shape"))?;
	if let Some(number) = row.number {
		object.insert("chapter_number".into(), f32_json(number));
	}
	if let Some(volume) = row.volume {
		object.insert("volume_number".into(), f32_json(volume));
	}
	object.insert("id".into(), json!(row.id));
	object.insert("trashed".into(), json!(row.trashed_at.is_some()));
	object.insert("isDownloaded".into(), json!(downloaded));
	Ok(value)
}

async fn chapters_json(state: &AppState, manga_id: i64) -> ApiResult<Value> {
	let rows: Vec<ChapterRow> =
		sqlx::query_as("SELECT * FROM chapter WHERE manga_id = ? ORDER BY source_order DESC, id ASC")
			.bind(manga_id)
			.fetch_all(&state.pool)
			.await?;
	let downloaded: HashSet<i64> = sqlx::query_scalar(
		"SELECT chapter_id FROM chapter_user WHERE user_id = ? AND is_downloaded = 1
		 AND chapter_id IN (SELECT id FROM chapter WHERE manga_id = ?)",
	)
	.bind(crate::USER_ID)
	.bind(manga_id)
	.fetch_all(&state.pool)
	.await?
	.into_iter()
	.collect();
	let chapters = rows
		.iter()
		.map(|row| chapter_json(row, downloaded.contains(&row.id)))
		.collect::<ApiResult<Vec<_>>>()?;
	Ok(json!(chapters))
}

pub async fn get_pages(State(state): State<Arc<AppState>>, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
	let _cache_lease = state.chapter_cache_gate.read().await;
	let cache_lock = state.chapter_cache_lock(id).await;
	let _chapter_cache = cache_lock.read().await;
	// a trashed chapter's files are gone
	let row = chapter_row(&state.pool, id).await?;
	if row.trashed_at.is_some() {
		return Err(ApiError::not_found("chapter is in the trash"));
	}
	crate::cache::touch_best_effort(&state.pool, id).await;
	// A usable finished product is authoritative: it keeps the chapter readable offline
	let pages = match crate::download::pages_from_product(&state, id).await? {
		Some(pages) => pages,
		None => crate::source::load_pages_under_lease(&state, id, false).await?,
	};
	let mut out = Vec::with_capacity(pages.len());
	let cache_revision = crate::cache::chapter_revision(&state.pool, id).await?;
	for page in pages {
		let mut value = serde_json::from_str::<Value>(&page.content)?;
		let object = value
			.as_object_mut()
			.ok_or_else(|| ApiError::bad_request("unexpected cached page shape"))?;
		object.insert("index".into(), json!(page.idx));
		object.insert("cacheRevision".into(), json!(cache_revision));
		if let (Some(width), Some(height)) = (page.width, page.height) {
			object.insert("width".into(), json!(width));
			object.insert("height".into(), json!(height));
		}
		out.push(value);
	}
	Ok(Json(json!(out)))
}

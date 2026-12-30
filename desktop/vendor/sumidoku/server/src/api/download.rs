use crate::download::DownloadManager;
use crate::error::ApiResult;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::response::Json;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueRequest {
	#[serde(default)]
	pub chapter_ids: Vec<i64>,
	#[serde(default)]
	pub manga_ids: Vec<i64>,
}

/// Whole-manga selection expands to the manga's untrashed chapters of remote sources: local
/// chapters are already on disk, so queueing them would be meaningless (same exclusion as
/// reader-ahead). Explicit chapter ids are passed through untouched.
async fn expand_manga_chapters(pool: &sqlx::SqlitePool, manga_ids: &[i64]) -> ApiResult<Vec<i64>> {
	let mut chapter_ids = Vec::new();
	for chunk in manga_ids.chunks(crate::api::MANGA_ID_QUERY_CHUNK) {
		let placeholders = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
		let sql = format!(
			"SELECT c.id FROM chapter c JOIN manga m ON m.id = c.manga_id JOIN source s ON s.id = m.source_id
			 WHERE c.manga_id IN ({placeholders}) AND c.trashed_at IS NULL AND s.kind != ?"
		);
		let mut query = sqlx::query_scalar::<_, i64>(&sql);
		for manga_id in chunk {
			query = query.bind(manga_id);
		}
		chapter_ids.extend(query.bind(crate::model::SOURCE_KIND_LOCAL).fetch_all(pool).await?);
	}
	Ok(chapter_ids)
}

pub async fn enqueue_downloads(
	State(state): State<Arc<AppState>>,
	Json(body): Json<EnqueueRequest>,
) -> ApiResult<Json<Value>> {
	let expanded = expand_manga_chapters(&state.pool, &body.manga_ids).await?;
	// the manager deduplicates within the list and against active rows
	let chapter_ids: Vec<i64> = body.chapter_ids.iter().chain(expanded.iter()).copied().collect();
	let queued = state.downloads().enqueue(&chapter_ids, crate::USER_ID).await;
	Ok(Json(json!({ "queued": queued })))
}

#[derive(Debug, sqlx::FromRow)]
struct DownloadRow {
	chapter_id: i64,
	status: String,
	format: String,
	path: Option<String>,
	error: Option<String>,
	retries: i64,
	created_at: i64,
	updated_at: i64,
	manga_id: i64,
	manga_title: String,
	chapter_title: Option<String>,
	chapter_number: Option<f64>,
	volume_number: Option<f64>,
}

pub(crate) async fn download_entries(
	state: &AppState,
	manager: &DownloadManager,
	manga_id: Option<i64>,
) -> ApiResult<Vec<Value>> {
	let rows: Vec<DownloadRow> = sqlx::query_as(
		"SELECT d.chapter_id, d.status, d.format, d.path, d.error, d.retries,
		 d.created_at, d.updated_at, m.id AS manga_id, m.title AS manga_title, c.title AS chapter_title,
		 c.number AS chapter_number, c.volume AS volume_number
		 FROM download d
		 JOIN chapter c ON c.id = d.chapter_id
		 JOIN manga m ON m.id = c.manga_id
		 WHERE d.user_id = ? AND d.dismissed_at IS NULL AND (? IS NULL OR m.id = ?)
		 ORDER BY CASE d.status
		 WHEN 'queued' THEN 0 WHEN 'downloading' THEN 1 WHEN 'error' THEN 2 ELSE 3 END, d.created_at ASC, d.chapter_id ASC",
	)
	.bind(crate::USER_ID)
	.bind(manga_id)
	.bind(manga_id)
	.fetch_all(&state.pool)
	.await?;
	let mut entries = Vec::with_capacity(rows.len());
	for row in rows {
		// downloaded/total of an in-flight download lives only in manager memory; other states get null
		let (downloaded, total) = if row.status == "downloading" {
			match manager.progress_of(row.chapter_id).await {
				Some((done, total)) => (json!(done), json!(total)),
				None => (Value::Null, Value::Null),
			}
		} else {
			(Value::Null, Value::Null)
		};
		entries.push(json!({
			"chapterId": row.chapter_id,
			"mangaId": row.manga_id,
			"mangaTitle": row.manga_title,
			"chapterTitle": row.chapter_title,
			"chapterNumber": row.chapter_number.map(super::f32_json),
			"volumeNumber": row.volume_number.map(super::f32_json),
			"status": row.status,
			"format": row.format,
			"path": row.path,
			"error": row.error,
			"retries": row.retries,
			"downloaded": downloaded,
			"total": total,
			"createdAt": row.created_at,
			"updatedAt": row.updated_at,
		}));
	}
	Ok(entries)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsQuery {
	pub manga_id: Option<i64>,
}

pub async fn list_downloads(
	State(state): State<Arc<AppState>>,
	Query(query): Query<DownloadsQuery>,
) -> ApiResult<Json<Value>> {
	let manager = state.downloads();
	Ok(Json(json!(download_entries(&state, &manager, query.manga_id).await?)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteDownloadsRequest {
	#[serde(default)]
	pub chapter_ids: Vec<i64>,
	#[serde(default)]
	pub manga_ids: Vec<i64>,
}

pub async fn delete_downloads(
	State(state): State<Arc<AppState>>,
	Json(body): Json<DeleteDownloadsRequest>,
) -> ApiResult<Json<Value>> {
	if body.manga_ids.is_empty() && body.chapter_ids.is_empty() {
		return Ok(Json(json!({ "deleted": 0 })));
	}
	let mut chapter_ids = Vec::new();
	for chunk in body.chapter_ids.chunks(crate::api::MANGA_ID_QUERY_CHUNK) {
		let placeholders = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
		let sql = format!(
			"SELECT chapter_id FROM download WHERE user_id = ? AND chapter_id IN ({placeholders})"
		);
		let mut query = sqlx::query_scalar::<_, i64>(&sql).bind(crate::USER_ID);
		for chapter_id in chunk {
			query = query.bind(chapter_id);
		}
		chapter_ids.extend(query.fetch_all(&state.pool).await?);
	}
	for chunk in body.manga_ids.chunks(crate::api::MANGA_ID_QUERY_CHUNK) {
		let placeholders = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
		let sql = format!(
			"SELECT d.chapter_id FROM download d JOIN chapter c ON c.id = d.chapter_id
			 WHERE d.user_id = ? AND c.manga_id IN ({placeholders})"
		);
		let mut query = sqlx::query_scalar::<_, i64>(&sql).bind(crate::USER_ID);
		for manga_id in chunk {
			query = query.bind(manga_id);
		}
		chapter_ids.extend(query.fetch_all(&state.pool).await?);
	}
	chapter_ids.sort_unstable();
	chapter_ids.dedup();
	let manager = state.downloads();
	let mut deleted = 0i64;
	for chapter_id in chapter_ids {
		if manager.delete(chapter_id, crate::USER_ID).await? {
			deleted += 1;
		}
	}
	Ok(Json(json!({ "deleted": deleted })))
}

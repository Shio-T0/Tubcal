use crate::error::{ApiError, ApiResult};
use crate::model::{ChapterRow, PageRow};
use crate::source::cover::bytes_response;
use crate::source::page_dimensions::{PageDimensionUpdate, image_dimensions, persist_measured};
use crate::source::{chapter_row, manga_row, page_image_blob};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{Value, json};
use std::sync::Arc;

pub async fn get_page(
	State(state): State<Arc<AppState>>,
	Path((id, index)): Path<(i64, i64)>,
) -> ApiResult<Response> {
	let _cache_lease = state.chapter_cache_gate.read().await;
	let cache_lock = state.chapter_cache_lock(id).await;
	let chapter_cache = cache_lock.read().await;
	let chapter = chapter_row(&state.pool, id).await?;
	// a trashed chapter's files are gone: refuse reads at the API boundary, not only in the web UI
	if chapter.trashed_at.is_some() {
		return Err(ApiError::not_found("chapter is in the trash"));
	}
	crate::cache::touch_best_effort(&state.pool, id).await;
	// A finished download product remains the reader source even after page metadata is refreshed.
	// Missing products fall back to source pages; actual product read errors propagate.
	if let Some((bytes, entry)) = crate::download::read_product_page(&state, id, index as usize).await? {
		return Ok(product_page_response(bytes, entry));
	}

	let mut pages = crate::source::load_pages_under_lease(&state, id, false).await?;
	let stale_materialized = crate::source::has_missing_materialized_page(&state, id, &pages).await?;
	let _chapter_cache = if stale_materialized {
		drop(chapter_cache);
		let chapter_write = cache_lock.write().await;
		if let Some((bytes, entry)) = crate::download::read_product_page(&state, id, index as usize).await? {
			return Ok(product_page_response(bytes, entry));
		}
		pages = crate::source::load_pages_under_lease(&state, id, false).await?;
		if crate::source::has_missing_materialized_page(&state, id, &pages).await? {
			crate::source::load_pages_under_lease(&state, id, true).await?;
		}
		let read = tokio::sync::RwLockWriteGuard::downgrade(chapter_write);
		pages = crate::source::load_pages_under_lease(&state, id, false).await?;
		read
	} else { chapter_cache };
	let Some(page) = pages.iter().find(|page| page.idx == index) else {
		return Err(ApiError::not_found("page not found"));
	};
	let stored: Value = serde_json::from_str(&page.content)?;
	let content = stored.get("content").cloned().unwrap_or(Value::Null);
	if let Some(text) = content.get("Text").and_then(Value::as_str) {
		return Ok(Json(json!({ "type": "text", "text": text })).into_response());
	}

	let (bytes, mime) = page_image_bytes(&state, &chapter, &content).await?;
	let dimensions = image_dimensions(&bytes);
	backfill_dimensions(&state, id, page, dimensions).await;
	Ok(bytes_response(bytes, &mime))
}

/// Read-path measurements backfill the page dimensions a download would have written. The SQL
/// guard preserves authoritative download measurements.
async fn backfill_dimensions(state: &Arc<AppState>, id: i64, page: &PageRow, dimensions: Option<(i64, i64)>) {
	if !page.dimensions_checked && dimensions.is_some() {
		let update = PageDimensionUpdate::new(page, dimensions);
		if let Err(error) = persist_measured(&state.pool, id, &[update]).await {
			tracing::warn!(chapter_id = id, index = page.idx, "page dimension backfill failed: {error:?}");
		}
	}
}

fn product_page_response(bytes: Vec<u8>, entry: String) -> Response {
	if crate::download::is_text_entry(&entry) {
		return Json(json!({ "type": "text", "text": String::from_utf8_lossy(&bytes) })).into_response();
	}
	bytes_response(bytes, crate::internal::local::image_mime(&entry))
}

async fn page_image_bytes(state: &Arc<AppState>, chapter: &ChapterRow, content: &Value) -> ApiResult<(Vec<u8>, String)> {
	if let Some(name) = content.get("Image").and_then(Value::as_str) {
		let bytes = page_image_blob(state, chapter.id, name).await?;
		return Ok((bytes, "image/png".to_string()));
	}
	let manga = manga_row(&state.pool, chapter.manga_id).await?;
	if let Some(entry) = content.get("Local").and_then(Value::as_str) {
		return crate::internal::local::read_page(
			&state.local_dirs(manga.source_id).await?,
			&state.local_zip,
			&manga.key,
			&chapter.key,
			entry,
		)
		.await;
	}
	crate::source::fetch_page(state, manga.source_id, content).await
}


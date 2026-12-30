//! Folders of one's own: adding one, and looking through them again.

use super::sources::{source_json, source_row};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::task::PRIORITY_MANUAL;
use axum::extract::State;
use axum::response::Json;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct FolderRequest {
	pub name: String,
	pub paths: Vec<String>,
}

pub async fn register_folder(
	State(state): State<Arc<AppState>>,
	Json(body): Json<FolderRequest>,
) -> ApiResult<Json<Value>> {
	let row = crate::internal::local::register_instance(&state, &body.name, &body.paths).await?;
	Ok(Json(source_json(&row, &Default::default())))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanRequest {
	/// One folder; absent = all that are switched on
	pub source_id: Option<i64>,
}

pub async fn scan_now(
	State(state): State<Arc<AppState>>,
	body: Option<Json<ScanRequest>>,
) -> ApiResult<Json<Value>> {
	let source_id = body.and_then(|Json(body)| body.source_id);
	if let Some(id) = source_id
		&& !source_row(&state, id).await?.is_local()
	{
		return Err(ApiError::bad_request("not a local source"));
	}
	// a manual scan is an explicit refresh: it opts into metadata re-reads
	crate::internal::local::scan::enqueue_scan(&state, source_id, PRIORITY_MANUAL, true).await?;
	Ok(Json(json!({ "ok": true })))
}

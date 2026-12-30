//! Lists of sources, and getting a source from one.

use super::sources::source_json;
use crate::error::ApiResult;
use crate::source::repo::{self, SourceRepoRow};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Json;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

fn repo_json(row: &SourceRepoRow) -> Value {
	json!({
		"id": row.id,
		"url": row.url,
		"name": row.name,
		"sourceCount": repo::cached_entries(row).len(),
		"fetchError": row.fetch_error,
	})
}

pub async fn list_repos(State(state): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
	let repos = repo::list_repos(&state.pool).await?;
	let out: Vec<Value> = repos.iter().map(repo_json).collect();
	Ok(Json(json!(out)))
}

#[derive(Debug, Deserialize)]
pub struct AddRepoRequest {
	pub url: String,
}

pub async fn add_repo(
	State(state): State<Arc<AppState>>,
	Json(body): Json<AddRepoRequest>,
) -> ApiResult<Json<Value>> {
	let url = repo::parse_repo_url(&body.url)?;
	let row = repo::add_repo(&state, url).await?;
	Ok(Json(repo_json(&row)))
}

pub async fn delete_repo(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
	repo::delete_repo(&state, id).await?;
	Ok(StatusCode::NO_CONTENT)
}

pub async fn refresh_repo(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
	let row = repo::refresh_repo(&state, id).await?;
	Ok(Json(repo_json(&row)))
}

#[derive(Debug, Deserialize)]
pub struct BrowseQuery {
	#[serde(default)]
	pub lang: String,
	#[serde(default)]
	pub query: String,
}

pub async fn browse_sources(
	State(state): State<Arc<AppState>>,
	Query(query): Query<BrowseQuery>,
) -> ApiResult<Json<Value>> {
	let items = repo::browse_sources(&state.pool, query.query.trim(), &query.lang.trim().to_lowercase()).await?;
	let out: Vec<Value> = items
		.iter()
		.map(|item| {
			json!({
				"key": item.entry.key,
				"name": item.entry.name,
				"languages": item.entry.languages,
				"contentRating": item.entry.content_rating,
				"repoId": item.repo_id,
				"installedId": item.installed_id,
			})
		})
		.collect();
	Ok(Json(json!(out)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallRequest {
	pub repo_id: i64,
	pub source_key: String,
}

pub async fn install_source(
	State(state): State<Arc<AppState>>,
	Json(body): Json<InstallRequest>,
) -> ApiResult<Json<Value>> {
	let row = repo::install_from_repo(&state, body.repo_id, &body.source_key).await?;
	let latest = repo::latest_versions(&state.pool).await?;
	Ok(Json(source_json(&row, &latest)))
}

pub async fn update_source(State(state): State<Arc<AppState>>, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
	let row = repo::update_source(&state, id).await?;
	let latest = repo::latest_versions(&state.pool).await?;
	Ok(Json(source_json(&row, &latest)))
}

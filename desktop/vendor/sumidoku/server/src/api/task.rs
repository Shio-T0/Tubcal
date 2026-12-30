use crate::error::ApiResult;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::response::Json;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct TasksQuery {
	/// Which states, with commas between them (pending,running,done,failed,cancelled)
	pub status: String,
}

pub async fn list_tasks(
	State(state): State<Arc<AppState>>,
	Query(query): Query<TasksQuery>,
) -> ApiResult<Json<Value>> {
	let statuses: Vec<String> = query.status.split(',').map(|status| status.trim().to_string()).collect();
	let tasks = state.tasks().list(&statuses).await?;
	let tasks: Vec<Value> = tasks.iter().map(|task| json!({ "id": task.id, "kind": task.kind, "status": task.status })).collect();
	Ok(Json(json!(tasks)))
}

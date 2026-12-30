//! What Read asks (`modules/read/src/read/sumidoku.rs` and `shops.rs`), and nothing more.

mod download;
mod local;
mod login;
mod manga;
mod oauth;
mod page;
mod repo;
mod settings;
mod sources;
mod task;

use crate::source::cover;
use crate::state::AppState;
use axum::Router;
use axum::routing::{delete, get, patch, post};
use serde_json::Value;
use std::sync::Arc;

/// SQLite caps the variables of a statement, so a long selection is asked for in parts
const MANGA_ID_QUERY_CHUNK: usize = 500;

pub fn router(state: Arc<AppState>) -> Router {
	Router::new()
		.route("/api/v1/sources", get(sources::list_sources))
		.route("/api/v1/sources/internal", post(local::register_folder))
		.route("/api/v1/sources/{id}", patch(sources::patch_source).delete(sources::delete_source))
		.route("/api/v1/sources/{id}/settings", get(sources::get_settings).put(sources::put_settings))
		.route("/api/v1/sources/{id}/notify", post(sources::notify_source))
		.route("/api/v1/sources/{id}/login/basic", post(login::basic_login))
		.route("/api/v1/sources/{id}/login/web", post(login::web_login))
		.route("/api/v1/sources/{id}/login/oauth/start", post(oauth::oauth_start))
		.route("/api/v1/sources/{id}/login/oauth/complete", post(oauth::oauth_complete))
		.route("/api/v1/sources/{id}/login/logout", post(login::logout))
		.route("/api/v1/sources/{id}/update", post(repo::update_source))
		.route("/api/v1/sources/{id}/search", post(sources::search_source))
		.route("/api/v1/sources/{id}/image", get(cover::get_source_image))
		.route("/api/v1/source-repos", get(repo::list_repos).post(repo::add_repo))
		.route("/api/v1/source-repos/sources", get(repo::browse_sources))
		.route("/api/v1/source-repos/install", post(repo::install_source))
		.route("/api/v1/source-repos/{id}", delete(repo::delete_repo))
		.route("/api/v1/source-repos/{id}/refresh", post(repo::refresh_repo))
		.route("/api/v1/manga", post(manga::register_manga))
		.route("/api/v1/manga/{id}", get(manga::get_manga))
		.route("/api/v1/manga/{id}/chapters", get(manga::get_chapters))
		.route("/api/v1/manga/{id}/cover", get(cover::get_cover))
		.route("/api/v1/chapter/{id}/pages", get(manga::get_pages))
		.route("/api/v1/chapter/{id}/page/{index}", get(page::get_page))
		.route("/api/v1/downloads", get(download::list_downloads).post(download::enqueue_downloads))
		.route("/api/v1/downloads/delete", post(download::delete_downloads))
		.route("/api/v1/local/scan", post(local::scan_now))
		.route("/api/v1/tasks", get(task::list_tasks))
		.with_state(state)
}

/// serde_json prints an f32 by widening to f64 with f64's shortest representation (281.1 becomes 281.1000061035156),
/// so re-render with f32's own shortest representation to get the clean decimal back
fn f32_json(value: f64) -> Value {
	format!("{}", value as f32)
		.parse::<f64>()
		.map(Value::from)
		.unwrap_or(Value::Null)
}

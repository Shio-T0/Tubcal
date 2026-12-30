//! The installed sources: the list of them, their settings, and searching in one.

use super::settings;
use crate::error::{ApiError, ApiResult};
use crate::model::{SOURCE_COLUMNS, SourceRow, default_value_to_json, json_to_default_value};
use crate::source::source_is_local;
use crate::state::{AppState, load_cookies, load_defaults};
use aidoku::Manga;
use aidoku_wasm::Error as SourceError;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Json;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) async fn source_row(state: &AppState, id: i64) -> ApiResult<SourceRow> {
	let row: Option<SourceRow> = sqlx::query_as(&format!("SELECT {SOURCE_COLUMNS} FROM source WHERE id = ?"))
		.bind(id)
		.fetch_optional(&state.pool)
		.await?;
	row.ok_or_else(|| ApiError::not_found("source not found"))
}

/// An installed source as Read hears of it; `updateVersion` is the newest version in the source lists,
/// when that's newer than the one here
pub(super) fn source_json(row: &SourceRow, latest: &HashMap<String, (i64, i64)>) -> Value {
	let update = latest
		.get(&row.key)
		.and_then(|&(version, _)| (version > row.version).then_some(version));
	json!({
		"id": row.id,
		"key": row.key,
		"name": row.name,
		"kind": row.kind,
		"version": row.version,
		"languages": row.languages.0,
		"contentRating": row.content_rating,
		"enabled": row.enabled,
		"updateVersion": update,
	})
}

pub async fn list_sources(State(state): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
	let rows: Vec<SourceRow> = sqlx::query_as(&format!("SELECT {SOURCE_COLUMNS} FROM source ORDER BY id"))
		.fetch_all(&state.pool)
		.await?;
	let latest = crate::source::repo::latest_versions(&state.pool).await?;
	let sources: Vec<Value> = rows.iter().map(|row| source_json(row, &latest)).collect();
	Ok(Json(json!(sources)))
}

#[derive(Debug, Deserialize)]
pub struct PatchRequest {
	pub enabled: bool,
}

pub async fn patch_source(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
	Json(body): Json<PatchRequest>,
) -> ApiResult<Json<Value>> {
	sqlx::query("UPDATE source SET enabled = ? WHERE id = ?")
		.bind(body.enabled)
		.bind(id)
		.execute(&state.pool)
		.await?;
	let row = source_row(&state, id).await?;
	if !body.enabled {
		state.evict_source(id).await;
	}
	let latest = crate::source::repo::latest_versions(&state.pool).await?;
	Ok(Json(source_json(&row, &latest)))
}

pub async fn delete_source(State(state): State<Arc<AppState>>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
	let row = source_row(&state, id).await?;
	state.evict_source(id).await;
	let mut tx = crate::db::begin_write(&state.pool).await?;
	let manga: Vec<i64> = sqlx::query_scalar("SELECT id FROM manga WHERE source_id = ?").bind(id).fetch_all(&mut *tx).await?;
	crate::store::source::delete(&mut tx, id).await?;
	tx.commit().await?;
	// SQLite gives a manga's number out again, and the next one with it would have this one's cover
	for manga in manga {
		crate::source::cover::invalidate_cache(&state.config.covers_dir, manga).await;
	}
	// a folder has no package
	if !row.is_local() {
		remove_source_package(&state.config.sources_dir(), std::path::Path::new(&row.wasm_path)).await;
	}
	Ok(StatusCode::NO_CONTENT)
}

/// Removes the `.aix` a source was installed from. Only paths inside `sources_dir` are touched; a
/// missing or undeletable package only warns — the database row is already gone.
async fn remove_source_package(sources_dir: &std::path::Path, wasm_path: &std::path::Path) {
	if !wasm_path.starts_with(sources_dir) {
		tracing::warn!(?wasm_path, "source package outside sources_dir left in place");
		return;
	}
	if let Err(e) = tokio::fs::remove_file(wasm_path).await {
		tracing::warn!(?wasm_path, "failed to remove source package: {e}");
	}
}

/// Reads a static json from the source package (source.json/settings.json) in the zip's `Payload/`;
/// missing or unparsable both yield None
async fn package_json(state: &AppState, id: i64, file: &str) -> ApiResult<Option<Value>> {
	let path = std::path::PathBuf::from(source_row(state, id).await?.wasm_path);
	let entry = format!("Payload/{file}");
	let raw = tokio::task::spawn_blocking(move || read_aix_entry(&path, &entry)).await.ok().flatten();
	Ok(raw.and_then(|raw| serde_json::from_slice(&raw).ok()))
}

/// Reads an entry under `Payload/` from an `.aix` (zip); non-zip or missing entry both yield None
fn read_aix_entry(path: &std::path::Path, entry: &str) -> Option<Vec<u8>> {
	use aidoku_wasm::package::{JSON_ENTRY_MAX, read_zip_entry};
	let file = std::fs::File::open(path).ok()?;
	let mut archive = zip::ZipArchive::new(file).ok()?;
	read_zip_entry(&mut archive, entry, JSON_ENTRY_MAX).ok()
}

#[derive(Debug, Deserialize)]
pub struct SearchRequest {
	pub query: Option<String>,
	pub page: Option<i32>,
}

/// Attaches sourceId to a source's search results; those met before also get their internal id
async fn attach_internal_ids(state: &AppState, source_id: i64, entries: Vec<Manga>) -> ApiResult<Vec<Value>> {
	let known: Vec<(String, i64)> = sqlx::query_as("SELECT key, id FROM manga WHERE source_id = ?")
		.bind(source_id)
		.fetch_all(&state.pool)
		.await?;
	let known: HashMap<String, i64> = known.into_iter().collect();
	entries
		.into_iter()
		.map(|manga| {
			let mut value = serde_json::to_value(&manga)?;
			let object = value
				.as_object_mut()
				.ok_or_else(|| ApiError::bad_request("unexpected manga shape"))?;
			object.insert("sourceId".into(), json!(source_id));
			if let Some(id) = known.get(&manga.key) {
				object.insert("id".into(), json!(id));
			}
			Ok(value)
		})
		.collect()
}

/// Escapes LIKE's special characters so the free-text query matches literally; every LIKE arm in the
/// search SQL declares ESCAPE '\' to make the backslash the escape character
fn escape_like(needle: &str) -> String {
	let mut out = String::with_capacity(needle.len());
	for ch in needle.chars() {
		if matches!(ch, '\\' | '%' | '_') {
			out.push('\\');
		}
		out.push(ch);
	}
	out
}

/// Searching a folder reads the scan index, never the filesystem. What's to be left out (exclusions and
/// multi-root shadowing) and the query run in SQL, so one request reads only the matching (id, key, title)
/// rows; the natural-sort order has no SQL expression, so ordering and pagination stay in Rust over that
/// already-filtered set.
async fn local_search(
	state: &AppState,
	source_id: i64,
	query: Option<&str>,
	page: i64,
	page_size: i64,
) -> ApiResult<(Vec<Value>, bool)> {
	let query = query.map(str::trim).filter(|q| !q.is_empty());
	// computed in Rust and bound as a JSON array so the id list never meets the bound-variable cap
	let hidden = crate::internal::local::hidden_manga_ids_json(state, source_id).await?;
	let mut sql = format!(
		"SELECT m.id, m.key, m.title FROM manga m WHERE m.source_id = ? AND m.trashed_at IS NULL{}",
		crate::internal::local::HIDDEN_CLAUSE
	);
	if query.is_some() {
		sql.push_str(
			" AND (LOWER(m.title) LIKE ? ESCAPE '\\'
			 OR EXISTS (SELECT 1 FROM json_each(m.authors) WHERE LOWER(value) LIKE ? ESCAPE '\\')
			 OR EXISTS (SELECT 1 FROM json_each(m.artists) WHERE LOWER(value) LIKE ? ESCAPE '\\')
			 OR EXISTS (SELECT 1 FROM json_each(m.tags) WHERE LOWER(value) LIKE ? ESCAPE '\\'))",
		);
	}
	let mut q = sqlx::query_as::<_, (i64, String, String)>(&sql).bind(source_id).bind(hidden);
	if let Some(needle) = query {
		// Bound as typed: LIKE already folds ASCII, and lowercasing in Rust would fold non-ASCII
		// capitals the column side keeps, so a title typed exactly ("Берсерк") would stop matching.
		// Escaping keeps % and _ literal
		let pattern = format!("%{}%", escape_like(needle));
		q = q.bind(pattern.clone()).bind(pattern.clone()).bind(pattern.clone()).bind(pattern);
	}
	let mut rows = q.fetch_all(&state.pool).await?;
	rows.sort_by(|a, b| crate::internal::local::natural_sort::compare(&a.1, &b.1));
	let offset = (page - 1).max(0) * page_size;
	let has_next = offset + page_size < rows.len() as i64;
	let entries = rows
		.into_iter()
		.skip(offset as usize)
		.take(page_size as usize)
		.map(|(id, key, title)| {
			let mut value = serde_json::to_value(Manga { key, title, ..Manga::default() })?;
			let object = value
				.as_object_mut()
				.ok_or_else(|| ApiError::bad_request("unexpected manga shape"))?;
			object.insert("sourceId".into(), json!(source_id));
			object.insert("id".into(), json!(id));
			Ok(value)
		})
		.collect::<ApiResult<Vec<_>>>()?;
	Ok((entries, has_next))
}

pub async fn search_source(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
	Json(body): Json<SearchRequest>,
) -> ApiResult<Json<Value>> {
	let page = body.page.unwrap_or(1).max(1);
	let (entries, has_next) = if source_is_local(&state.pool, id).await? {
		local_search(&state, id, body.query.as_deref(), page as i64, 20).await?
	} else {
		let handle = state.get_handle(id).await?;
		let result = handle.get_search_manga_list(body.query, page).await?;
		(attach_internal_ids(&state, id, result.entries).await?, result.has_next_page)
	};
	Ok(Json(json!({ "entries": entries, "hasNextPage": has_next })))
}

pub(super) async fn current_values(state: &AppState, source_id: i64) -> ApiResult<Value> {
	let defaults = load_defaults(&state.pool, source_id).await?;
	let values: serde_json::Map<String, Value> = defaults
		.iter()
		.map(|(key, value)| (key.clone(), default_value_to_json(value)))
		.collect();
	Ok(Value::Object(values))
}

/// Settings-definition loading: static settings.json merged with dynamic get_settings (static first, dynamic appended,
/// same-key deduped — aligned with AidokuRunner's staticSettings + getSettings()); dynamic items also seed
/// default values, aligned with Runner's register(defaults:)
pub(super) async fn load_settings_items(
	state: &AppState,
	id: i64,
	handle: &aidoku_wasm::SourceHandle,
) -> ApiResult<Vec<Value>> {
	let static_items = package_json(state, id, "settings.json")
		.await?
		.map(|raw| settings::normalize_static_settings(&raw))
		.unwrap_or_default();
	if !handle.features().dynamic_settings {
		return Ok(static_items);
	}
	match handle.get_settings().await {
		Ok(settings) => {
			let dynamic_items = serde_json::to_value(settings)?
				.as_array()
				.cloned()
				.unwrap_or_default();
			crate::source::seed_dynamic_defaults(&state.pool, id, &dynamic_items)
				.await
				.map_err(ApiError::internal)?;
			Ok(settings::merge_settings(static_items, dynamic_items))
		}
		Err(SourceError::Unimplemented | SourceError::Unsupported(_)) => Ok(static_items),
		Err(e) => Err(ApiError::from(e)),
	}
}

/// A folder's settings (there's no wasm package, so the definition is written here). Read words them itself
/// (`shops.rs`, `folder_words`). The types "list" and "checkbox" are a folder's own: Aidoku has none such.
async fn local_settings_doc(state: &AppState, id: i64) -> ApiResult<Value> {
	let item = |ty: &str, key: &str, title: &str, value: Value| {
		json!({
			"type": ty, "key": key, "title": title, "value": value,
			"notification": null, "requires": null, "requires_false": null,
		})
	};
	let toggle = |default: bool| json!({ "Toggle": { "default": default } });
	Ok(json!({
		"settings": [
			item("list", "paths", "Folders", json!("list")),
			item("text", "oneshotsDir", "Folder with single books", json!({ "Text": { "secure": null, "default": null } })),
			item("list", "exclusions", "Folders to leave out", json!("list")),
			item("checkbox", "forceModifiedTime", "Notice replaced files", toggle(false)),
			item("checkbox", "analyzePages", "Count pages in advance", toggle(true)),
			item("checkbox", "analyzeMetadata", "Read details in the files", toggle(true)),
		],
		"values": {
			"paths": state.local_dirs(id).await?.iter().map(|dir| dir.to_string_lossy()).collect::<Vec<_>>(),
			"oneshotsDir": state.local_oneshots_dir(id).await?,
			"exclusions": state.local_exclusions(id).await?,
			"forceModifiedTime": state.local_force_modified_time(id).await?,
			"analyzePages": state.local_analyze_pages(id).await?,
			"analyzeMetadata": state.local_analyze_metadata(id).await?,
		},
	}))
}

pub async fn get_settings(State(state): State<Arc<AppState>>, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
	let row = source_row(&state, id).await?;
	if row.is_local() {
		return Ok(Json(local_settings_doc(&state, id).await?));
	}
	let handle = state.get_handle(id).await?;
	let doc = package_json(&state, id, "source.json")
		.await?
		.unwrap_or_else(|| json!({}));
	let mut items = load_settings_items(&state, id, &handle).await?;
	// Synthetic settings rank before static/dynamic settings, aligned with AidokuRunner's extraSettings (language before base url);
	// when the source itself already declares the same key, the synthetic item is skipped so the list never shows two same-key settings
	let declared = settings::declared_keys(&items);
	let extras = [settings::language_setting(&doc), settings::base_url_setting(&doc, row.base_url.as_deref())];
	let extras: Vec<Value> = extras.into_iter().flatten().filter(|extra| !settings::clashes(extra, &declared)).collect();
	items.splice(0..0, extras);
	let values = current_values(&state, id).await?;
	Ok(Json(json!({
		"settings": items,
		"values": values,
	})))
}

/// What the query says under a name. serde_urlencoded rejects duplicate keys; notify may repeat (one save can change
/// several settings with notifications, delivered one by one), so parse by hand
fn params(raw: Option<&str>, name: &str) -> Vec<String> {
	raw.map(|q| {
		url::form_urlencoded::parse(q.as_bytes())
			.filter_map(|(k, v)| (k == name).then(|| v.into_owned()))
			.collect()
	})
	.unwrap_or_default()
}

/// One of a folder's settings as it's kept; None takes it back to what it is by itself
async fn local_setting(key: &str, value: &Value) -> ApiResult<Option<Value>> {
	let wrong = |what: &str| ApiError::bad_request(format!("{key} must be {what}"));
	let list = || serde_json::from_value::<Vec<String>>(value.clone()).map_err(|_| wrong("a list"));
	Ok(match key {
		// checked against the filesystem, before anything is written
		"paths" => Some(json!(crate::internal::local::validate_paths(&list()?).await?)),
		"oneshotsDir" | "exclusions" | "forceModifiedTime" | "analyzePages" | "analyzeMetadata" if value.is_null() => None,
		"oneshotsDir" => Some(json!(value.as_str().ok_or_else(|| wrong("a name"))?.trim())),
		"exclusions" => {
			Some(json!(list()?.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>()))
		}
		"forceModifiedTime" | "analyzePages" | "analyzeMetadata" => {
			Some(json!(value.as_bool().ok_or_else(|| wrong("true or false"))?))
		}
		_ => return Err(ApiError::bad_request(format!("unknown setting: {key}"))),
	})
}

async fn put_local_settings(state: &Arc<AppState>, id: i64, body: &HashMap<String, Value>) -> ApiResult<Value> {
	let mut writes = Vec::with_capacity(body.len());
	for (key, value) in body {
		writes.push((key, local_setting(key, value).await?));
	}
	let mut tx = crate::db::begin_write(&state.pool).await?;
	for (key, value) in writes {
		match value {
			None => {
				sqlx::query("DELETE FROM source_setting WHERE source_id = ? AND key = ?")
					.bind(id)
					.bind(key)
					.execute(&mut *tx)
					.await?;
			}
			Some(value) => write_setting(&mut tx, id, key, &value).await?,
		}
	}
	tx.commit().await?;
	// Editing what the scan goes by scans the folder again. A live scan would converge on the old inputs
	// mid-flight, so it is cancelled first and the fresh one runs against the new values from the top
	if body.keys().any(|key| !key.starts_with("analyze")) {
		crate::internal::local::scan::cancel_instance_scan(state, id).await;
		if let Err(e) = crate::internal::local::scan::enqueue_scan(state, Some(id), crate::task::PRIORITY_MANUAL, true).await {
			tracing::warn!(source_id = id, "enqueue rescan on settings change failed: {}", e.message());
		}
	}
	Ok(local_settings_doc(state, id).await?["values"].clone())
}

async fn write_setting(conn: &mut sqlx::SqliteConnection, id: i64, key: &str, value: &Value) -> ApiResult<()> {
	sqlx::query(
		"INSERT INTO source_setting (source_id, key, value) VALUES (?, ?, ?)
		 ON CONFLICT (source_id, key) DO UPDATE SET value = excluded.value",
	)
	.bind(id)
	.bind(key)
	.bind(serde_json::to_string(&json_to_default_value(value))?)
	.execute(conn)
	.await?;
	Ok(())
}

/// `typed` names the settings whose value you wrote yourself, by hand and in full: a host in one of those may be on
/// your own network. A choice isn't one, and what a source gives as its default isn't either: those are its words
pub async fn put_settings(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
	RawQuery(raw): RawQuery,
	Json(body): Json<HashMap<String, Value>>,
) -> ApiResult<Json<Value>> {
	if source_row(&state, id).await?.is_local() {
		let values = put_local_settings(&state, id, &body).await?;
		return Ok(Json(json!({ "values": values })));
	}
	let mut tx = crate::db::begin_write(&state.pool).await?;
	for (key, value) in &body {
		write_setting(&mut tx, id, key, value).await?;
	}
	for key in params(raw.as_deref(), "typed") {
		let words: Vec<&str> = match body.get(&key) {
			Some(Value::String(word)) => vec![word],
			Some(Value::Array(words)) => words.iter().filter_map(Value::as_str).collect(),
			_ => continue,
		};
		crate::server_state::set_typed(&mut tx, id, &key, &words).await?;
	}
	tx.commit().await?;
	// A stopped instance picks up the new values on its next lazy load, and has nobody to notify
	if let Some(handle) = restart_if_loaded(&state, id).await?
		&& handle.features().notification
	{
		for notify in params(raw.as_deref(), "notify") {
			handle.handle_notification(notify).await?;
		}
	}
	let values = current_values(&state, id).await?;
	Ok(Json(json!({ "values": values })))
}

#[derive(Debug, Deserialize)]
pub struct NotifyRequest {
	pub notification: String,
}

/// Sends the notification straight to the running (or lazily started) instance without a restart — the press
/// semantics of a Button setting (Aidoku app: pressing fires handleNotification, instance state kept)
pub async fn notify_source(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
	Json(body): Json<NotifyRequest>,
) -> ApiResult<Json<Value>> {
	let handle = state.get_handle(id).await?;
	if !handle.features().notification {
		return Err(ApiError::unsupported_501("source does not support notifications"));
	}
	handle.handle_notification(body.notification).await?;
	Ok(Json(json!({ "ok": true })))
}

/// Hot-restart only when the instance is running (swapping defaults/cookies); a stopped one picks up the new values on its next lazy load
pub(super) async fn restart_if_loaded(
	state: &AppState,
	id: i64,
) -> ApiResult<Option<Arc<aidoku_wasm::SourceHandle>>> {
	let handle = state
		.sources
		.read()
		.await
		.get(&id)
		.map(|entry| entry.handle.clone());
	if let Some(handle) = &handle {
		let defaults = load_defaults(&state.pool, id).await?;
		let cookies = load_cookies(&state.pool, id).await?;
		let reach = crate::server_state::reach(&state.pool, id).await?;
		handle.restart_with(defaults, cookies, reach).await?;
	}
	Ok(handle)
}

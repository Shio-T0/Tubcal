//! Aidoku-style source repositories: fetching/caching/parsing of index JSON, cross-repo browsing and .aix installs.
//! The schema mirrors the upstream Aidoku app (Aidoku/Core/Sources/SourceList/): an index is
//! {name, feedbackURL?, sources:[ExternalSourceInfo]}; version is a monotonically increasing integer;
//! downloadURL resolves per RFC3986 against the index URL; lang/nsfw/file are legacy deprecated
//! fields (file→sources/<file>), accepted for compatibility when parsing
//!
//! A list is a stranger's, and what it calls a source is up to it. So a source belongs to the list it came from
//! (`server_state::list_of`): only that one updates it. Else any list you add could put its own program in the place of
//! one you're signed in with, by its name and a higher version.

use crate::error::{ApiError, ApiResult};
use crate::model::{SOURCE_COLUMNS, SOURCE_KIND_LOCAL, SourceRow, unix_now};
use crate::server_state;
use crate::source::web::Web;
use crate::state::AppState;
use aidoku_wasm::package::WASM_PAYLOAD_MAX;
use aidoku_wasm::reach::Reach;
use reqwest::Url;
use serde::Deserialize;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// A real index is about a hundred KiB, so 4 MiB leaves ample headroom
const INDEX_MAX: u64 = 4 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

/// Unified outward message: fetch/parse failures are not differentiated; details go to the logs only
const INDEX_FETCH_MSG: &str = "failed to fetch repository index";
const PACKAGE_FETCH_MSG: &str = "failed to download source package";

#[derive(Debug, sqlx::FromRow)]
pub struct SourceRepoRow {
	pub id: i64,
	pub url: String,
	pub name: Option<String>,
	pub index_json: Option<String>,
	pub fetch_error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoIndex {
	name: Option<String>,
	sources: Vec<IndexSource>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexSource {
	id: String,
	name: Option<String>,
	version: i64,
	// An all-caps abbreviation that camelCase cannot derive
	#[serde(rename = "downloadURL")]
	download_url: Option<String>,
	languages: Option<Vec<String>>,
	content_rating: Option<i64>,
	alt_names: Option<Vec<String>>,
	lang: Option<String>,
	nsfw: Option<i64>,
	file: Option<String>,
}

/// A parsed repo source entry: URLs already resolved to absolute against the repo address
#[derive(Debug, Clone)]
pub struct RepoEntry {
	pub key: String,
	pub name: String,
	pub version: i64,
	pub languages: Vec<String>,
	pub content_rating: i64,
	pub download_url: Option<String>,
	pub alt_names: Vec<String>,
}

pub struct ParsedIndex {
	pub name: Option<String>,
	pub entries: Vec<RepoEntry>,
}

fn resolve_url(base: &Url, raw: Option<&str>, legacy: Option<&str>) -> Option<String> {
	let raw = raw.map(str::to_string).or_else(|| legacy.map(|file| format!("sources/{file}")))?;
	base.join(&raw).ok().map(|u| u.to_string())
}

/// Parses and validates raw index text; URLs resolve against base. A missing sources array means a bad index
pub fn parse_index(raw: &[u8], base: &Url) -> Result<ParsedIndex, String> {
	let index: RepoIndex = serde_json::from_slice(raw).map_err(|e| format!("parse index: {e}"))?;
	let entries = index
		.sources
		.into_iter()
		.map(|s| RepoEntry {
			name: s.name.clone().unwrap_or_else(|| s.id.clone()),
			key: s.id,
			version: s.version,
			languages: s
				.languages
				.or_else(|| s.lang.map(|l| vec![l]))
				.unwrap_or_default(),
			content_rating: s.content_rating.or(s.nsfw).unwrap_or(0),
			download_url: resolve_url(base, s.download_url.as_deref(), s.file.as_deref()),
			alt_names: s.alt_names.unwrap_or_default(),
		})
		.collect();
	Ok(ParsedIndex {
		name: index.name,
		entries,
	})
}

/// Repo URLs allow only http/https; one on your own network is fine
pub fn parse_repo_url(raw: &str) -> ApiResult<Url> {
	let url = Url::parse(raw).map_err(|_| ApiError::bad_request("invalid repository url"))?;
	if !matches!(url.scheme(), "http" | "https") {
		return Err(ApiError::bad_request("repository url must be http or https"));
	}
	Ok(url)
}

/// GET with an overall timeout and a size cap; error details go to the logs, outward messages stay unified. `list` is
/// the list's own address, which you typed: it may be on your own network, and so may its sources beside it
async fn fetch_capped(web: &Web, url: &Url, list: &str, max: u64) -> Result<Vec<u8>, String> {
	let reach = Reach::typed([list]);
	let fetch = async {
		let mut response = web.get(url, None, &reach).await.map_err(|e| format!("request: {e}"))?;
		if let Some(len) = response.content_length()
			&& len > max
		{
			return Err(format!("body exceeds {max} bytes"));
		}
		let mut out = Vec::new();
		while let Some(chunk) = response.chunk().await.map_err(|e| format!("read body: {e}"))? {
			if out.len() as u64 + chunk.len() as u64 > max {
				return Err(format!("body exceeds {max} bytes"));
			}
			out.extend_from_slice(&chunk);
		}
		Ok(out)
	};
	match tokio::time::timeout(FETCH_TIMEOUT, fetch).await {
		Ok(result) => result,
		Err(_) => Err("request timed out".into()),
	}
}

async fn fetch_index(state: &AppState, url: &Url) -> Result<(String, ParsedIndex), String> {
	let raw = fetch_capped(&state.web, url, url.as_str(), INDEX_MAX).await?;
	let parsed = parse_index(&raw, url)?;
	Ok((String::from_utf8_lossy(&raw).into_owned(), parsed))
}

pub async fn repo_row(pool: &SqlitePool, id: i64) -> ApiResult<SourceRepoRow> {
	let row: Option<SourceRepoRow> = sqlx::query_as(
		"SELECT id, url, name, index_json, fetch_error FROM source_repo WHERE id = ?",
	)
	.bind(id)
	.fetch_optional(pool)
	.await?;
	row.ok_or_else(|| ApiError::not_found("repository not found"))
}

pub async fn list_repos(pool: &SqlitePool) -> ApiResult<Vec<SourceRepoRow>> {
	let rows = sqlx::query_as(
		"SELECT id, url, name, index_json, fetch_error FROM source_repo ORDER BY id",
	)
	.fetch_all(pool)
	.await?;
	Ok(rows)
}

pub async fn add_repo(state: &Arc<AppState>, url: Url) -> ApiResult<SourceRepoRow> {
	let existing: Option<(i64,)> = sqlx::query_as("SELECT id FROM source_repo WHERE url = ?")
		.bind(url.as_str())
		.fetch_optional(&state.pool)
		.await?;
	if existing.is_some() {
		return Err(ApiError::duplicate("repository already added"));
	}
	let (raw, parsed) = fetch_index(state, &url).await.map_err(|detail| {
		tracing::warn!(url = %url, "add repository failed: {detail}");
		ApiError::bad_gateway(INDEX_FETCH_MSG)
	})?;
	let now = unix_now();
	let result = sqlx::query(
		"INSERT INTO source_repo (url, name, index_json, added_at, fetched_at) VALUES (?, ?, ?, ?, ?)",
	)
	.bind(url.as_str())
	.bind(&parsed.name)
	.bind(&raw)
	.bind(now)
	.bind(now)
	.execute(&state.pool)
	.await?;
	let id = result.last_insert_rowid();
	tracing::info!(repo = id, entries = parsed.entries.len(), "source repository added");
	repo_row(&state.pool, id).await
}

pub async fn delete_repo(state: &Arc<AppState>, id: i64) -> ApiResult<()> {
	let row = repo_row(&state.pool, id).await?;
	let mut tx = crate::db::begin_write(&state.pool).await?;
	// SQLite gives a list's number out again. Its sources go by its address from here on
	let sources: Vec<i64> = sqlx::query_scalar("SELECT id FROM source WHERE repo_id = ?").bind(id).fetch_all(&mut *tx).await?;
	for source in sources {
		if server_state::list_of(&mut tx, source).await?.is_some_and(|url| url == row.url) {
			server_state::set_list(&mut tx, source, &row.url).await?;
		}
	}
	sqlx::query("UPDATE source SET repo_id = NULL WHERE repo_id = ?").bind(id).execute(&mut *tx).await?;
	sqlx::query("DELETE FROM source_repo WHERE id = ?").bind(id).execute(&mut *tx).await?;
	tx.commit().await?;
	Ok(())
}

/// Refreshing re-pulls the index and updates the cache; on failure the cache is kept and the error lands in fetch_error for the UI to mark stale
pub async fn refresh_repo(state: &Arc<AppState>, id: i64) -> ApiResult<SourceRepoRow> {
	let row = repo_row(&state.pool, id).await?;
	let url = parse_repo_url(&row.url)?;
	match fetch_index(state, &url).await {
		Ok((raw, parsed)) => {
			sqlx::query(
				"UPDATE source_repo SET name = ?, index_json = ?, fetch_error = NULL, fetched_at = ? WHERE id = ?",
			)
			.bind(&parsed.name)
			.bind(&raw)
			.bind(unix_now())
			.bind(id)
			.execute(&state.pool)
			.await?;
			let row = repo_row(&state.pool, id).await?;
			tracing::info!(repo = id, entries = parsed.entries.len(), "source repository refreshed");
			Ok(row)
		}
		Err(detail) => {
			tracing::warn!(url = %row.url, "refresh repository failed: {detail}");
			sqlx::query("UPDATE source_repo SET fetch_error = ? WHERE id = ?")
				.bind(INDEX_FETCH_MSG)
				.bind(id)
				.execute(&state.pool)
				.await?;
			Err(ApiError::bad_gateway(INDEX_FETCH_MSG))
		}
	}
}

/// Scheduled entry point: refreshes each repo's index in turn. A failed repo keeps its old cache with fetch_error
/// recorded (see refresh_repo); here we only log and move to the next, never blocking each other
pub async fn refresh_all(state: &Arc<AppState>) {
	for repo in list_repos(&state.pool).await.unwrap_or_default() {
		if let Err(e) = refresh_repo(state, repo.id).await {
			tracing::warn!(repo = repo.id, url = %repo.url, "scheduled repository refresh failed: {e:?}");
		}
	}
}

/// Periodic refresh task: interval's first tick completes immediately, so the first run waits a full period
pub async fn run_periodic_refresh(state: Arc<AppState>, interval_hours: u64) {
	let mut interval = tokio::time::interval(Duration::from_secs(interval_hours * 3600));
	interval.tick().await;
	loop {
		interval.tick().await;
		refresh_all(&state).await;
	}
}

/// The list every installed source came from, by the source's key
async fn lists_of_installed(pool: &SqlitePool) -> ApiResult<HashMap<String, String>> {
	let installed: Vec<(String, i64)> =
		sqlx::query_as("SELECT key, id FROM source WHERE kind <> ?").bind(SOURCE_KIND_LOCAL).fetch_all(pool).await?;
	let mut db = pool.acquire().await?;
	let mut lists = HashMap::new();
	for (key, id) in installed {
		if let Some(url) = server_state::list_of(&mut db, id).await? {
			lists.insert(key, url);
		}
	}
	Ok(lists)
}

/// Each installed source's newest version in the list it came from, and that list; the single source of truth for update
/// detection (Aidoku semantics: an integer version strictly greater than installed counts as an update)
pub async fn latest_versions(pool: &SqlitePool) -> ApiResult<HashMap<String, (i64, i64)>> {
	let lists = lists_of_installed(pool).await?;
	let repos = list_repos(pool).await?;
	let mut latest: HashMap<String, (i64, i64)> = HashMap::new();
	for repo in repos {
		let Some(raw) = &repo.index_json else { continue };
		let Ok(base) = Url::parse(&repo.url) else { continue };
		let parsed = match parse_index(raw.as_bytes(), &base) {
			Ok(parsed) => parsed,
			Err(e) => {
				tracing::warn!(repo = repo.id, "skip unparsable cached index: {e}");
				continue;
			}
		};
		for entry in parsed.entries {
			if lists.get(&entry.key) != Some(&repo.url) {
				continue;
			}
			let replace = latest
				.get(&entry.key)
				.is_none_or(|&(version, _)| entry.version > version);
			if replace {
				latest.insert(entry.key, (entry.version, repo.id));
			}
		}
	}
	Ok(latest)
}

pub fn cached_entries(repo: &SourceRepoRow) -> Vec<RepoEntry> {
	let Some(raw) = &repo.index_json else { return Vec::new() };
	let Ok(base) = Url::parse(&repo.url) else { return Vec::new() };
	match parse_index(raw.as_bytes(), &base) {
		Ok(parsed) => parsed.entries,
		Err(e) => {
			tracing::warn!(repo = repo.id, "skip unparsable cached index: {e}");
			Vec::new()
		}
	}
}

fn lang_matches(entry_langs: &[String], want: &str) -> bool {
	if want.is_empty() {
		return true;
	}
	// multi/All sources (e.g. mangadex) match any language filter, per Aidoku convention
	entry_langs.iter().any(|l| {
		let l = l.to_ascii_lowercase();
		l == "multi" || l == "all" || l == want
	})
}

fn query_matches(entry: &RepoEntry, query: &str) -> bool {
	if query.is_empty() {
		return true;
	}
	let q = query.to_lowercase();
	entry.name.to_lowercase().contains(&q)
		|| entry.key.to_lowercase().contains(&q)
		|| entry.alt_names.iter().any(|n| n.to_lowercase().contains(&q))
}

pub struct BrowseItem {
	pub repo_id: i64,
	pub entry: RepoEntry,
	/// None for one whose own list is gone too: installing it from this one is how it gets updates again
	pub installed_id: Option<i64>,
}

/// Cross-repo browsing: reads the cache only, so an unreachable repo does not affect results. An empty `lang` (in
/// small letters) or `query` lets everything through
pub async fn browse_sources(pool: &SqlitePool, query: &str, lang: &str) -> ApiResult<Vec<BrowseItem>> {
	let installed: Vec<(String, i64)> = sqlx::query_as("SELECT key, id FROM source").fetch_all(pool).await?;
	let installed: HashMap<String, i64> = installed.into_iter().collect();
	let lists = lists_of_installed(pool).await?;
	let repos = list_repos(pool).await?;
	let looked_after = |key: &str| lists.get(key).is_some_and(|url| repos.iter().any(|repo| repo.url == *url));
	let mut out = Vec::new();
	for repo in &repos {
		for entry in cached_entries(repo) {
			if !lang_matches(&entry.languages, lang) || !query_matches(&entry, query) {
				continue;
			}
			out.push(BrowseItem {
				repo_id: repo.id,
				installed_id: installed.get(&entry.key).copied().filter(|_| looked_after(&entry.key)),
				entry,
			});
		}
	}
	out.sort_by(|a, b| {
		a.entry
			.name
			.to_lowercase()
			.cmp(&b.entry.name.to_lowercase())
			.then_with(|| a.entry.key.cmp(&b.entry.key))
			.then_with(|| a.repo_id.cmp(&b.repo_id))
	});
	Ok(out)
}

/// Whether a source may be put in from this list: (its number when it's here already, whether it starts afresh)
async fn admit(state: &AppState, url: &str, key: &str) -> ApiResult<(Option<i64>, bool)> {
	let mut db = state.pool.acquire().await?;
	// on Windows and macOS two names that differ in capitals are one file
	let here: Vec<(i64, String)> =
		sqlx::query_as("SELECT id, key FROM source WHERE LOWER(key) = LOWER(?)").bind(key).fetch_all(&mut *db).await?;
	let Some((id, there)) = here.into_iter().next() else {
		return Ok((None, false));
	};
	let taken = || ApiError::conflict("other_list", "This source is here already, from another list. Remove it first.");
	if there != key {
		return Err(taken());
	}
	let list = server_state::list_of(&mut db, id).await?;
	if list.as_deref() == Some(url) {
		return Ok((Some(id), false));
	}
	let looked_after: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM source_repo WHERE url = ?)")
		.bind(list.unwrap_or_default())
		.fetch_one(&mut *db)
		.await?;
	if looked_after { Err(taken()) } else { Ok((Some(id), true)) }
}

/// Downloads the .aix into the sources directory and registers it. When that fails, what was there before is there again.
/// A source whose own list is gone can come from another one: its books stay, but its settings, sign-ins and the hosts
/// you typed for it don't go to a program somebody else wrote
pub async fn install_from_repo(state: &Arc<AppState>, repo_id: i64, key: &str) -> ApiResult<SourceRow> {
	let row = repo_row(&state.pool, repo_id).await?;
	let entry = cached_entries(&row)
		.into_iter()
		.find(|e| e.key == key)
		.ok_or_else(|| ApiError::not_found("source not found in repository"))?;
	if !crate::source::valid_source_key(key) {
		return Err(ApiError::bad_request("invalid source key"));
	}
	let (installed, afresh) = admit(state, &row.url, key).await?;
	let Some(download_url) = &entry.download_url else {
		return Err(ApiError::bad_gateway(PACKAGE_FETCH_MSG));
	};
	let url = parse_repo_url(download_url)?;
	let bytes = fetch_capped(&state.web, &url, &row.url, WASM_PAYLOAD_MAX)
		.await
		.map_err(|detail| {
			tracing::warn!(url = %url, "download package failed: {detail}");
			ApiError::bad_gateway(PACKAGE_FETCH_MSG)
		})?;

	let path = state.config.sources_dir().join(format!("{key}.aix"));
	let tmp = state.config.sources_dir().join(format!(".{key}.aix.tmp"));
	let before = state.config.sources_dir().join(format!(".{key}.aix.before"));
	let io = |e| ApiError::from(sqlx::Error::Io(e));
	tokio::fs::write(&tmp, &bytes).await.map_err(io)?;
	let package = match crate::source::open_aix(&tmp).await {
		Ok(package) if package.key == key => package,
		other => {
			let _ = tokio::fs::remove_file(&tmp).await;
			match other {
				Ok(package) => tracing::warn!(key, other = package.key, "package manifest id mismatch"),
				Err(reason) => tracing::warn!(key, "unusable package: {reason}"),
			}
			return Err(ApiError::bad_gateway(PACKAGE_FETCH_MSG));
		}
	};
	if let Some(id) = installed.filter(|_| afresh) {
		// it would go on writing down what it had
		state.evict_source(id).await;
	}
	let kept = match tokio::fs::copy(&path, &before).await {
		Ok(_) => true,
		Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
		Err(e) => return Err(io(e)),
	};
	let registered = match tokio::fs::rename(&tmp, &path).await {
		Ok(()) => crate::source::register_aix(state, &package, &path, &row, afresh).await,
		Err(e) => Err(format!("put in place: {e}")),
	};
	if let Err(reason) = registered {
		let _ = if kept { tokio::fs::rename(&before, &path).await } else { tokio::fs::remove_file(&path).await };
		tracing::warn!(key, "install package failed: {reason}");
		return Err(ApiError::bad_gateway(PACKAGE_FETCH_MSG));
	}
	if kept {
		let _ = tokio::fs::remove_file(&before).await;
	}

	let source: SourceRow = sqlx::query_as(&format!("SELECT {SOURCE_COLUMNS} FROM source WHERE key = ?"))
		.bind(key)
		.fetch_one(&state.pool)
		.await?;
	// On update, kick out the running instance so the next call lazily loads the new package
	state.evict_source(source.id).await;
	tracing::info!(repo = repo_id, key, version = source.version, bytes = bytes.len(), "source package installed");
	Ok(source)
}

/// Single-source update: takes the newest version in the list it came from, acting only when strictly greater
/// than installed; when crossing the new package manifest's breakingChangeVersion, runs a key migration (see the rekey module)
pub async fn update_source(state: &Arc<AppState>, source_id: i64) -> ApiResult<SourceRow> {
	let row: Option<(String, i64)> = sqlx::query_as("SELECT key, version FROM source WHERE id = ?")
		.bind(source_id)
		.fetch_optional(&state.pool)
		.await?;
	let Some((key, version)) = row else {
		return Err(ApiError::not_found("source not found"));
	};
	let latest = latest_versions(&state.pool).await?;
	match latest.get(&key) {
		Some(&(new_version, repo_id)) if new_version > version => {
			let source = install_from_repo(state, repo_id, &key).await?;
			// The new version is in either way: a title whose key couldn't be moved is only looked for again
			if let Err(e) = crate::source::rekey::migrate_after_update(state, source.id, version).await {
				tracing::warn!(key, "post-update key migration failed: {e:?}");
			}
			Ok(source)
		}
		_ => Err(ApiError::no_update(format!("source {key} is up to date"))),
	}
}


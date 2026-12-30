pub mod cover;
pub mod downsample;
pub mod page_dimensions;
pub mod rekey;
pub mod repo;
pub mod web;

use crate::error::{ApiError, ApiResult};
use crate::model::{
	ChapterRow, MangaRow, PageRow, chapter_from_row, json_to_default_value, manga_from_row, unix_now,
};
use crate::state::{AppState, load_cookies, load_defaults};
use aidoku::{Chapter, Manga, PageContext};
use aidoku_wasm::{DefaultValue, SourceConfig, SourceHandle};
use sqlx::SqlitePool;
use unicode_normalization::UnicodeNormalization;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

/// source.key allows only this character set
pub(crate) fn valid_source_key(key: &str) -> bool {
	!key.is_empty()
		&& key
			.chars()
			.all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// The key a manifest declares
fn manifest_key(doc: &serde_json::Value) -> Result<String, String> {
	let info = doc.get("info").ok_or("missing info")?;
	let key = info
		.get("id")
		.and_then(|v| v.as_str())
		.ok_or("missing info.id")?
		.to_string();
	if !valid_source_key(&key) {
		return Err(format!("invalid source key {key:?}"));
	}
	if key == crate::model::LOCAL_SOURCE_KEY {
		return Err(format!("source key {key:?} is reserved for the built-in local source"));
	}
	Ok(key)
}

/// What an .aix says of itself
pub(crate) struct AixPackage {
	pub key: String,
	doc: serde_json::Value,
	settings: Option<serde_json::Value>,
}

/// Reads an .aix that lies on disk, to be sure of it before it's put anywhere
pub(crate) async fn open_aix(path: &Path) -> Result<AixPackage, String> {
	let path = path.to_path_buf();
	// Zip parsing is synchronous IO, offloaded to the blocking pool; package contents stay in memory, never extracted to disk
	tokio::task::spawn_blocking(move || read_aix_package(&path)).await.map_err(|e| format!("join: {e}"))?
}

fn read_aix_package(path: &Path) -> Result<AixPackage, String> {
	use aidoku_wasm::package::{
		JSON_ENTRY_MAX, MANIFEST_ENTRY, SETTINGS_ENTRY, WASM_ENTRY, WASM_PAYLOAD_MAX, read_zip_entry,
	};
	let file = std::fs::File::open(path).map_err(|e| format!("open: {e}"))?;
	let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("invalid archive: {e}"))?;
	let raw = read_zip_entry(&mut archive, MANIFEST_ENTRY, JSON_ENTRY_MAX)?;
	let doc: serde_json::Value =
		serde_json::from_slice(&raw).map_err(|e| format!("parse {MANIFEST_ENTRY}: {e}"))?;
	// The payload must be genuinely readable (CRC checked along the way)
	read_zip_entry(&mut archive, WASM_ENTRY, WASM_PAYLOAD_MAX)?;
	let settings = read_zip_entry(&mut archive, SETTINGS_ENTRY, JSON_ENTRY_MAX)
		.ok()
		.and_then(|raw| match serde_json::from_slice(&raw) {
			Ok(settings) => Some(settings),
			Err(e) => {
				tracing::warn!(path = %path.display(), "skip unparsable settings.json: {e}");
				None
			}
		});
	Ok(AixPackage { key: manifest_key(&doc)?, doc, settings })
}

/// Puts the .aix at `path` among the installed sources. `afresh` is for one that's here already and that comes from
/// somebody else now: it gets nothing of what the one before it had
pub(crate) async fn register_aix(
	state: &AppState,
	package: &AixPackage,
	path: &Path,
	list: &repo::SourceRepoRow,
	afresh: bool,
) -> Result<(), String> {
	let pool = &state.pool;
	let AixPackage { key, doc, settings } = package;
	let wasm = path.display().to_string();
	let info = doc.get("info").ok_or("missing info")?;
	let name = info
		.get("name")
		.and_then(|v| v.as_str())
		.unwrap_or(key)
		.to_string();
	let version = info.get("version").and_then(|v| v.as_i64()).unwrap_or(0);
	// Aidoku's breakingChangeVersion lives in the manifest's config section (SourceInfo.Configuration)
	let breaking_change_version = doc
		.get("config")
		.and_then(|c| c.get("breakingChangeVersion"))
		.and_then(|v| v.as_i64())
		.unwrap_or(0);
	// The raw config section lands in the DB: the DTO exposure and the per-source concurrency cap both read it
	let config = doc
		.get("config")
		.filter(|c| c.is_object())
		.map(|c| c.to_string());
	let base_url = info
		.get("url")
		.and_then(|v| v.as_str())
		.map(str::to_string);
	let content_rating = info
		.get("contentRating")
		.and_then(|v| v.as_i64())
		.unwrap_or(0);
	// languages allows the {"code","isDefault"} object form, but the column stores only language codes: every
	// consumer decodes [String], and storing the raw form would 500 the source list and other queries; isDefault is
	// consumed by the synthesis/seeding paths that read the manifest text
	let languages = serde_json::json!(source_languages(doc)
		.into_iter()
		.map(|(code, _)| code)
		.collect::<Vec<_>>())
	.to_string();
	let now = unix_now();

	let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM source WHERE key = ?")
		.bind(key)
		.fetch_optional(pool)
		.await
		.map_err(|e| format!("db: {e}"))?;
	// The dynamic value is the source of truth for base_url: once stored, the synthesized setting's candidates and seed and the login host fallback all come from the row
	let base_url = resolve_dynamic_base_url(state, key, &wasm, existing.filter(|_| !afresh), doc).await.or(base_url);
	let mut tx = crate::db::begin_write(pool).await.map_err(|e| format!("db: {e}"))?;
	let id = if let Some(id) = existing {
		if afresh {
			forget_owner(&mut tx, id).await.map_err(|e| format!("forget: {e:?}"))?;
		}
		// An existing source keeps enabled and source_setting; only the metadata is refreshed
		sqlx::query(
			"UPDATE source SET name = ?, version = ?, languages = ?, content_rating = ?,
			 base_url = ?, breaking_change_version = ?, config = ?, wasm_path = ?, updated_at = ? WHERE id = ?",
		)
		.bind(name)
		.bind(version)
		.bind(languages)
		.bind(content_rating)
		.bind(base_url)
		.bind(breaking_change_version)
		.bind(config)
		.bind(wasm)
		.bind(now)
		.bind(id)
		.execute(&mut *tx)
		.await
		.map_err(|e| format!("db: {e}"))?;
		id
	} else {
		let result = sqlx::query(
			"INSERT INTO source (key, name, version, languages, content_rating, base_url,
			 breaking_change_version, config, wasm_path, enabled, installed_at, updated_at)
			 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)",
		)
		.bind(key)
		.bind(name)
		.bind(version)
		.bind(languages)
		.bind(content_rating)
		.bind(base_url)
		.bind(breaking_change_version)
		.bind(config)
		.bind(wasm)
		.bind(now)
		.bind(now)
		.execute(&mut *tx)
		.await
		.map_err(|e| format!("db: {e}"))?;
		result.last_insert_rowid()
	};
	sqlx::query("UPDATE source SET repo_id = ? WHERE id = ?")
		.bind(list.id)
		.bind(id)
		.execute(&mut *tx)
		.await
		.map_err(|e| format!("db: {e}"))?;
	crate::server_state::set_list(&mut tx, id, &list.url).await.map_err(|e| format!("db: {e:?}"))?;
	tx.commit().await.map_err(|e| format!("db: {e}"))?;
	seed_source_defaults(pool, id, settings.as_ref(), doc).await
}

/// What a source knows of you: its settings with the names, passwords and tokens in them, its cookies, and the hosts
/// of yours that you typed
async fn forget_owner(db: &mut sqlx::SqliteConnection, source_id: i64) -> ApiResult<()> {
	for table in ["source_setting", "source_cookie"] {
		sqlx::query(&format!("DELETE FROM {table} WHERE source_id = ?")).bind(source_id).execute(&mut *db).await?;
	}
	crate::server_state::forget_reach(db, source_id).await
}

/// Mirrors the register(defaults:) semantics of Aidoku installing a source: seeds the language list and settings.json defaults.
/// The source reads these keys at runtime via defaults.get (e.g. mangadex's contentRating) and fails outright when they are missing
pub(crate) async fn seed_source_defaults(
	pool: &SqlitePool,
	source_id: i64,
	settings: Option<&serde_json::Value>,
	doc: &serde_json::Value,
) -> Result<(), String> {
	let mut seeds: Vec<(String, DefaultValue)> = Vec::new();
	if let Some((key, langs)) = default_languages(doc) {
		seeds.push((key, langs));
	}
	// With allowsBaseUrlSelect the app synthesizes a base-url setting defaulting to the first candidate
	// (the dynamically resolved value prepended to info.url + info.urls); sources like copymanga always read defaults.get("url")
	let allows_select = doc
		.get("config")
		.and_then(|c| c.get("allowsBaseUrlSelect"))
		.and_then(|v| v.as_bool())
		.unwrap_or(false);
	if allows_select {
		let persisted: Option<(Option<String>,)> = sqlx::query_as("SELECT base_url FROM source WHERE id = ?")
			.bind(source_id)
			.fetch_optional(pool)
			.await
			.map_err(|e| format!("db: {e}"))?;
		let urls = candidate_urls(doc, persisted.and_then(|row| row.0).as_deref());
		if urls.len() > 1 {
			seeds.push(("url".to_string(), DefaultValue::String(urls[0].clone())));
		}
	}
	if let Some(settings) = settings {
		collect_setting_defaults(settings, &mut seeds);
	}
	seed_defaults(pool, source_id, seeds).await
}

/// Called after a successful `get_settings`: seeds the defaults the source declares in code into the DB, mirroring
/// AidokuRunner's `register(defaults:)` inside getSettings()
pub(crate) async fn seed_dynamic_defaults(
	pool: &SqlitePool,
	source_id: i64,
	settings: &[serde_json::Value],
) -> Result<(), String> {
	let mut seeds = Vec::new();
	collect_dynamic_defaults(settings, &mut seeds);
	seed_defaults(pool, source_id, seeds).await
}

/// Seeds defaults: a missing row is seeded directly; an existing row gets the new default only when its current
/// value still equals the previously seeded one (a materialized UserDefaults register(defaults:) — a key never set
/// always resolves to the current default); user-changed values are kept. Rows stored before the migration have
/// seeded_value NULL and are conservatively treated as user values
async fn seed_defaults(
	pool: &SqlitePool,
	source_id: i64,
	seeds: Vec<(String, DefaultValue)>,
) -> Result<(), String> {
	for (key, value) in seeds {
		let raw = serde_json::to_string(&value).map_err(|e| format!("encode default: {e}"))?;
		sqlx::query(
			"INSERT INTO source_setting (source_id, key, value, seeded_value) VALUES (?, ?, ?, ?)
			 ON CONFLICT (source_id, key) DO UPDATE SET
			 value = CASE WHEN source_setting.value IS source_setting.seeded_value THEN excluded.value
			              ELSE source_setting.value END,
			 seeded_value = excluded.seeded_value",
		)
		.bind(source_id)
		.bind(&key)
		.bind(&raw)
		.bind(&raw)
		.execute(pool)
		.await
		.map_err(|e| format!("db: {e}"))?;
	}
	Ok(())
}

/// The source-declared base url list: info.url first, then info.urls in order (mirroring AidokuRunner's urls assembly)
pub(crate) fn source_urls(doc: &serde_json::Value) -> Vec<String> {
	let info = doc.get("info");
	let mut urls: Vec<String> = info
		.and_then(|i| i.get("url"))
		.and_then(|v| v.as_str())
		.map(str::to_string)
		.into_iter()
		.collect();
	if let Some(more) = info.and_then(|i| i.get("urls")).and_then(|v| v.as_array()) {
		urls.extend(more.iter().filter_map(|u| u.as_str()).map(str::to_string));
	}
	urls
}

/// The candidate list for the synthesized base-url setting: the persisted base_url (dynamically resolved value or
/// the package's static value) is prepended per AidokuRunner semantics, unless already in the package list. At
/// registration the row's base_url is always the current package's resolution, and the settings endpoint and seeding
/// share this assembly, so candidates and the default never diverge
pub(crate) fn candidate_urls(doc: &serde_json::Value, persisted: Option<&str>) -> Vec<String> {
	let mut urls = source_urls(doc);
	if let Some(persisted) = persisted
		&& !urls.iter().any(|u| u == persisted)
	{
		urls.insert(0, persisted.to_string());
	}
	urls
}

/// Resolves the dynamic base URL at install/update (gated on features.base_url, mirroring AidokuRunner init's
/// `try? getBaseUrl()`: a missing export, a failed call, or an invalid return value only warns and falls back to the
/// package's static value). The one-shot instance carries the DB's current defaults/cookies — Runner resolves with
/// UserDefaults already holding the last registration's values; a fresh install has none
async fn resolve_dynamic_base_url(
	state: &AppState,
	key: &str,
	wasm_path: &str,
	existing_id: Option<i64>,
	doc: &serde_json::Value,
) -> Option<String> {
	let mut config = SourceConfig::new(key, wasm_path);
	config.limits = state.config.wasm_limits();
	config.user_agent = state.config.user_agent.clone();
	let langs: Vec<String> = source_languages(doc).into_iter().map(|(code, _)| code).collect();
	config.accept_language = aidoku_wasm::default_accept_language(&langs);
	if let Some(id) = existing_id {
		config.defaults = load_defaults(&state.pool, id).await.ok()?;
		config.cookies = load_cookies(&state.pool, id).await.ok()?;
		config.reach = crate::server_state::reach(&state.pool, id).await.ok()?;
	}
	let (handle, features) = match SourceHandle::spawn_with_source_limit(config, state.call_semaphore.clone(), None).await {
		Ok(spawned) => spawned,
		Err(e) => {
			tracing::warn!(key, "spawn for base url resolution failed: {e}");
			return None;
		}
	};
	let resolved = if features.base_url {
		match handle.get_base_url().await {
			Ok(url) => Some(url),
			Err(e) => {
				tracing::warn!(key, "get_base_url failed: {e}");
				None
			}
		}
	} else {
		None
	};
	handle.shutdown().await;
	let resolved = resolved.filter(|url| {
		let valid = url::Url::parse(url).is_ok();
		if !valid {
			tracing::warn!(key, url, "ignore invalid dynamic base url");
		}
		valid
	});
	resolved
}

/// The source-declared language list: (code, isDefault), in declaration order; string entries carry no isDefault mark
pub(crate) fn source_languages(doc: &serde_json::Value) -> Vec<(String, bool)> {
	let Some(langs) = doc
		.get("info")
		.and_then(|i| i.get("languages"))
		.and_then(|v| v.as_array())
	else {
		return Vec::new();
	};
	let mut codes: Vec<(String, bool)> = Vec::new();
	for lang in langs {
		match lang {
			serde_json::Value::String(code) => codes.push((code.clone(), false)),
			serde_json::Value::Object(_) => {
				let code = lang
					.get("code")
					.or_else(|| lang.get("value"))
					.and_then(|v| v.as_str());
				if let Some(code) = code {
					let is_default = lang
						.get("isDefault")
						.and_then(|v| v.as_bool())
						.unwrap_or(false);
					codes.push((code.to_string(), is_default));
				}
			}
			_ => {}
		}
	}
	codes
}

/// With languageSelectType == "single" the language setting is single-choice (key language), otherwise multi-choice (key languages)
pub(crate) fn language_select_single(doc: &serde_json::Value) -> bool {
	doc.get("config")
		.and_then(|c| c.get("languageSelectType"))
		.and_then(|v| v.as_str())
		== Some("single")
}

/// The server has no device language, so the default degrades to isDefault-first, falling back to the first entry
/// (AidokuRunner intersects with the device language; the difference is recorded in docs/architecture.md)
pub(crate) fn default_language_pick(langs: &[(String, bool)]) -> Vec<String> {
	let picked: Vec<String> = langs
		.iter()
		.filter(|(_, is_default)| *is_default)
		.map(|(code, _)| code.clone())
		.collect();
	if picked.is_empty() {
		langs
			.first()
			.map(|(code, _)| vec![code.clone()])
			.unwrap_or_default()
	} else {
		picked
	}
}

/// The language-setting seed for multi-language sources: the setting exists only with >1 language; key and value
/// type follow languageSelectType (multiple → languages: StringArray, single → language: String).
fn default_languages(doc: &serde_json::Value) -> Option<(String, DefaultValue)> {
	let langs = source_languages(doc);
	if langs.len() < 2 {
		return None;
	}
	let picked = default_language_pick(&langs);
	if language_select_single(doc) {
		Some(("language".to_string(), DefaultValue::String(picked[0].clone())))
	} else {
		Some(("languages".to_string(), DefaultValue::StringArray(picked)))
	}
}

fn collect_setting_defaults(
	items: &serde_json::Value,
	out: &mut Vec<(String, DefaultValue)>,
) {
	let Some(items) = items.as_array() else { return };
	for item in items {
		let ty = item.get("type").and_then(|v| v.as_str());
		// group and page are both containers: AidokuRunner's loadSettingsDefaults recurses into both
		if matches!(ty, Some("group") | Some("page")) {
			if let Some(children) = item.get("items") {
				collect_setting_defaults(children, out);
			}
			continue;
		}
		// Mirroring AidokuRunner loadSettingsDefaults: an explicit default wins (null counts as absent);
		// when absent, select/picker fall to the first candidate, switch to false, the rest are not seeded
		let default = item
			.get("default")
			.filter(|v| !v.is_null())
			.cloned()
			.or_else(|| match ty {
				Some("select") | Some("picker") => item
					.get("values")
					.and_then(|v| v.as_array())
					.and_then(|v| v.first())
					.cloned(),
				Some("switch") => Some(serde_json::Value::Bool(false)),
				_ => None,
			});
		let (Some(key), Some(default)) =
			(item.get("key").and_then(|v| v.as_str()), default)
		else {
			continue;
		};
		// Seeding Null would still be an invalid value for defaults.get, so don't waste a row
		let value = json_to_default_value(&default);
		if !matches!(value, DefaultValue::Null) {
			out.push((key.to_string(), value));
		}
	}
}

/// Defaults of dynamic settings (the nested shape exported by `get_settings`), same rules as `collect_setting_defaults`:
/// group/page recurse, select/picker without an explicit default fall to the first candidate, the rest are taken only when a default exists
fn collect_dynamic_defaults(
	items: &[serde_json::Value],
	out: &mut Vec<(String, DefaultValue)>,
) {
	for item in items {
		let Some(value) = item.get("value") else { continue };
		if let Some(container) = value.get("Group").or_else(|| value.get("Page")) {
			if let Some(children) = container.get("items").and_then(|v| v.as_array()) {
				collect_dynamic_defaults(children, out);
			}
			continue;
		}
		let Some(key) = item.get("key").and_then(|v| v.as_str()) else {
			continue;
		};
		let Some(default) = dynamic_default(value) else {
			continue;
		};
		let value = json_to_default_value(&default);
		if !matches!(value, DefaultValue::Null) {
			out.push((key.to_string(), value));
		}
	}
}

/// The default of one dynamic setting item; without an explicit default, select/picker degrade to the first candidate
fn dynamic_default(value: &serde_json::Value) -> Option<serde_json::Value> {
	let (kind, body) = value.as_object()?.iter().next()?;
	if let Some(default) = body.get("default").filter(|v| !v.is_null()) {
		return Some(default.clone());
	}
	match kind.as_str() {
		"Select" | "Picker" => body
			.get("values")
			.and_then(|v| v.as_array())
			.and_then(|v| v.first())
			.cloned(),
		_ => None,
	}
}

/// Upserts the detail fields by (source_id, key); timestamps are stamped by the caller as needed.
/// Takes a connection rather than the pool: migration and similar flows wrap the upsert in their own transaction
pub async fn upsert_manga(
	conn: &mut sqlx::SqliteConnection,
	source_id: i64,
	manga: &Manga,
	initialized: bool,
	fetched_details: bool,
	fetched_chapters: bool,
) -> ApiResult<i64> {
	let now = unix_now();
	let authors = serde_json::to_string(&manga.authors.clone().unwrap_or_default())?;
	let artists = serde_json::to_string(&manga.artists.clone().unwrap_or_default())?;
	let tags = serde_json::to_string(&manga.tags.clone().unwrap_or_default())?;
	crate::store::manga::upsert_from_source(
		conn,
		source_id,
		&manga.key,
		&crate::store::manga::MangaFields {
			title: &manga.title,
			authors: &authors,
			artists: &artists,
			description: manga.description.as_deref(),
			tags: &tags,
			status: manga.status as i64,
			content_rating: manga.content_rating as i64,
			viewer: manga.viewer as i64,
			cover_url: manga.cover.as_deref(),
			url: manga.url.as_deref(),
			initialized,
			update_strategy: manga.update_strategy as i64,
		},
		&crate::store::manga::FetchTimes {
			next_update_time: manga.next_update_time,
			last_fetched_at: fetched_details.then_some(now),
			chapters_last_fetched_at: fetched_chapters.then_some(now),
			now,
		},
	)
	.await?;

	let (id,): (i64,) = sqlx::query_as("SELECT id FROM manga WHERE source_id = ? AND key = ?")
		.bind(source_id)
		.bind(&manga.key)
		.fetch_one(&mut *conn)
		.await?;
	if fetched_details {
		crate::store::manga::set_last_fetched_at(conn, id, now).await?;
	}
	if fetched_chapters {
		crate::store::manga::set_chapters_fetched_at(conn, id, now).await?;
	}
	Ok(id)
}

pub struct ReconcileOutcome {
	/// How many chapters weren't known before
	pub added: usize,
	/// Trash-mode tallies (0 in delete mode): vanished chapters flagged trashed, and previously trashed
	/// chapters whose key reappeared (restored in place by the upsert clearing trashed_at)
	pub trashed: i64,
	pub restored: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct ExistingChapter {
	id: i64,
	key: String,
	number: Option<f64>,
	trashed_at: Option<i64>,
}

/// Chapter reconciliation: source_order takes the index in the source's response; a vanished chapter with a
/// download row is locked and kept, otherwise deleted.
pub async fn reconcile_chapters(conn: &mut sqlx::SqliteConnection, manga_id: i64, chapters: &[Chapter]) -> ApiResult<()> {
	reconcile_chapters_detailed(conn, manga_id, chapters, &[], false).await?;
	Ok(())
}

/// Chapter keys in protected are never treated as vanished (entries the local source's scan failed to read —
/// kmrs's failed-directory protection); a protected entry also covers the keys below it, since a container that
/// failed to read was never walked and its chapters cannot enter the set one by one.
///
/// `trash` switches the vanished-chapter handling to the local source's kmrs-style trash bin: instead of
/// deleting, the row is flagged trashed_at and keeps its page cache and progress until purged; an incoming
/// key always clears the flag, so a reappearing entry restores in place (a same-dir rename needs no user action)
pub async fn reconcile_chapters_detailed(
	conn: &mut sqlx::SqliteConnection,
	manga_id: i64,
	chapters: &[Chapter],
	protected: &[String],
	trash: bool,
) -> ApiResult<ReconcileOutcome> {
	let now = unix_now();
	// When the source has exactly one language, fill it into language-less chapters (mirroring AidokuRunner)
	let fill_language: Option<String> =
		sqlx::query_as::<_, (sqlx::types::Json<Vec<String>>,)>(
			"SELECT s.languages FROM manga m JOIN source s ON s.id = m.source_id WHERE m.id = ?",
		)
		.bind(manga_id)
		.fetch_optional(&mut *conn)
		.await?
		.and_then(|(languages,)| match languages.0.as_slice() {
			[only] => Some(only.clone()),
			_ => None,
		});
	let existing: Vec<ExistingChapter> = sqlx::query_as(
		"SELECT id, key, number, trashed_at FROM chapter WHERE manga_id = ?",
	)
	.bind(manga_id)
	.fetch_all(&mut *conn)
	.await?;
	let known: HashSet<String> = existing.iter().map(|chapter| chapter.key.clone()).collect();
	let incoming: HashSet<String> = chapters.iter().map(|chapter| chapter.key.clone()).collect();
	let is_protected = |key: &str| {
		protected
			.iter()
			.any(|entry| key == entry || key.starts_with(&format!("{entry}/")))
	};
	let mut seen = HashSet::with_capacity(chapters.len());
	let mut new_chapters = Vec::new();
	for chapter in chapters {
		if seen.insert(chapter.key.clone()) && !known.contains(&chapter.key) {
			new_chapters.push(chapter);
		}
	}
	let mut rekeyed_ids = HashSet::new();
	for chapter in &new_chapters {
		let Some(number) = chapter.chapter_number.map(|n| n as f64) else {
			continue;
		};
		let mut old_matches = existing.iter().filter(|old| {
			!incoming.contains(&old.key) && !is_protected(&old.key) && old.number == Some(number)
		});
		let Some(old) = old_matches.next() else {
			continue;
		};
		if old_matches.next().is_some()
			|| new_chapters
				.iter()
				.filter(|candidate| candidate.chapter_number.map(|n| n as f64) == Some(number))
				.count() != 1
		{
			continue;
		}
		sqlx::query("DELETE FROM page WHERE chapter_id = ?")
			.bind(old.id)
			.execute(&mut *conn)
			.await?;
		crate::store::chapter::rekey(conn, old.id, &chapter.key).await?;
		rekeyed_ids.insert(old.id);
	}
	for (index, chapter) in chapters.iter().enumerate() {
		let scanlators = serde_json::to_string(&chapter.scanlators.clone().unwrap_or_default())?;
		// whitespace-only titles fold to NULL, matching the Aidoku host's "" -> nil
		// normalization; the webui treats both as "no title" either way
		let title = chapter
			.title
			.as_ref()
			.filter(|t| !t.trim().is_empty())
			.cloned();
		let language = chapter
			.language
			.as_ref()
			.filter(|l| !l.is_empty())
			.cloned()
			.or_else(|| fill_language.clone());
		crate::store::chapter::upsert_from_source(
			conn,
			manga_id,
			&crate::store::chapter::ChapterFields {
				key: &chapter.key,
				title: title.as_deref(),
				number: chapter.chapter_number.map(|n| n as f64),
				volume: chapter.volume_number.map(|n| n as f64),
				scanlators: &scanlators,
				language: language.as_deref(),
				thumbnail: chapter.thumbnail.as_deref(),
				url: chapter.url.as_deref(),
				date_uploaded: chapter.date_uploaded,
				source_order: index as i64,
				locked: chapter.locked,
			},
			now,
		)
		.await?;
	}
	let mut trashed_count = 0;
	for old in &existing {
		if seen.contains(&old.key) || rekeyed_ids.contains(&old.id) || is_protected(&old.key) {
			continue;
		}
		let has_download: Option<(i64,)> =
			sqlx::query_as("SELECT 1 FROM download WHERE chapter_id = ? LIMIT 1")
				.bind(old.id)
				.fetch_optional(&mut *conn)
				.await?;
		if has_download.is_some() {
			crate::store::chapter::lock(conn, old.id).await?;
		} else if trash {
			trashed_count += crate::store::chapter::trash(conn, old.id, now).await? as i64;
		} else {
			crate::store::chapter::delete(conn, old.id).await?;
		}
	}
	let restored_count = existing
		.iter()
		.filter(|old| old.trashed_at.is_some() && (seen.contains(&old.key) || rekeyed_ids.contains(&old.id)))
		.count() as i64;
	Ok(ReconcileOutcome {
		added: new_chapters.len(),
		trashed: trashed_count,
		restored: restored_count,
	})
}

pub async fn manga_row(pool: &SqlitePool, id: i64) -> ApiResult<MangaRow> {
	let row: Option<MangaRow> = sqlx::query_as(
		"SELECT id, source_id, key, title, authors, artists, description, tags, status,
		 content_rating, viewer, cover_url, url, update_strategy, next_update_time, last_fetched_at
		 FROM manga WHERE id = ?",
	)
	.bind(id)
	.fetch_optional(pool)
	.await?;
	row.ok_or_else(|| ApiError::not_found("manga not found"))
}

pub async fn chapter_row(pool: &SqlitePool, id: i64) -> ApiResult<ChapterRow> {
	let row: Option<ChapterRow> = sqlx::query_as(
		"SELECT id, manga_id, key, title, number, volume, scanlators, language, thumbnail, url,
		 date_uploaded, source_order, locked, trashed_at
		 FROM chapter WHERE id = ?",
	)
	.bind(id)
	.fetch_optional(pool)
	.await?;
	row.ok_or_else(|| ApiError::not_found("chapter not found"))
}

/// Derives an instance slug from a display name: lowercase alphanumeric runs joined with -; no usable
/// character at all means no key can be built. Alphanumeric is Unicode-aware — a CJK name like 漫画
/// slugs to 漫画 rather than failing.
/// Names are NFC-normalized before lowercasing so canonically equivalent spellings share a slug.
pub(crate) fn slugify(name: &str) -> Option<String> {
	let mut slug = String::new();
	let mut dash = false;
	for c in name.nfc().flat_map(char::to_lowercase) {
		if c.is_alphanumeric() {
			if dash && !slug.is_empty() {
				slug.push('-');
			}
			slug.push(c);
			dash = false;
		} else {
			dash = true;
		}
	}
	(!slug.is_empty()).then_some(slug)
}

/// The built-in local source (kind = local) has no wasm instance; chapters/pages/covers all take the filesystem branch
pub(crate) async fn source_is_local(pool: &SqlitePool, source_id: i64) -> ApiResult<bool> {	Ok(source_kind(pool, source_id).await? == crate::model::SOURCE_KIND_LOCAL)
}

async fn source_kind(pool: &SqlitePool, source_id: i64) -> ApiResult<String> {
	let kind: Option<(String,)> = sqlx::query_as("SELECT kind FROM source WHERE id = ?")
		.bind(source_id)
		.fetch_optional(pool)
		.await?;
	Ok(kind.map(|(k,)| k).unwrap_or_default())
}

/// Reads the page cache; on a miss, pulls get_page_list from the source and stores the batch in the cache
pub async fn load_pages(
	state: &Arc<AppState>,
	chapter_id: i64,
) -> ApiResult<Vec<PageRow>> {
	let _lease = state.chapter_cache_gate.read().await;
	let lock = state.chapter_cache_lock(chapter_id).await;
	let _chapter = lock.read().await;
	load_pages_under_lease(state, chapter_id, false).await
}

/// Caller holds `chapter_cache_gate` for reading. Use from a request or whole-download operation
/// that already owns the lease, avoiding a second read-lock acquisition behind a waiting clearer.
pub async fn load_pages_under_lease(
	state: &Arc<AppState>,
	chapter_id: i64,
	refresh: bool,
) -> ApiResult<Vec<PageRow>> {
	if !refresh {
		let cached: Vec<PageRow> = sqlx::query_as(
			"SELECT idx, content, width, height, dimensions_checked FROM page WHERE chapter_id = ? ORDER BY idx ASC",
		)
		.bind(chapter_id)
		.fetch_all(&state.pool)
		.await?;
		if !cached.is_empty() {
			crate::cache::touch_best_effort(&state.pool, chapter_id).await;
			return Ok(cached);
		}
	}
	let build_lock = state.chapter_cache_build_lock(chapter_id).await;
	let _build = build_lock.lock().await;
	if !refresh {
		let cached: Vec<PageRow> = sqlx::query_as("SELECT idx, content, width, height, dimensions_checked FROM page WHERE chapter_id = ? ORDER BY idx ASC")
			.bind(chapter_id).fetch_all(&state.pool).await?;
		if !cached.is_empty() {
			crate::cache::touch_best_effort(&state.pool, chapter_id).await;
			return Ok(cached);
		}
	}
	let chapter = chapter_row(&state.pool, chapter_id).await?;
	let manga = manga_row(&state.pool, chapter.manga_id).await?;
	if source_is_local(&state.pool, manga.source_id).await? {
		let (entries, compatible) = crate::internal::local::chapter_pages(
			&state.local_dirs(manga.source_id).await?,
			&state.local_zip,
			&manga.key,
			&chapter.key,
		)
		.await?;
		// A local chapter has no materialized blobs, but may have cached page assets from its prior generation.
		let blob_dir = state.config.page_blobs_dir().join(chapter_id.to_string());
		let previous = blob_dir.with_extension("previous");
		let _ = tokio::fs::remove_dir_all(&previous).await;
		let had_previous = match tokio::fs::rename(&blob_dir, &previous).await {
			Ok(()) => true,
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
			Err(error) => {
				return Err(ApiError::internal(format!("stage old local page blobs: {error}")));
			}
		};
		let rows: Vec<serde_json::Value> = entries
			.iter()
			.map(|entry| crate::internal::local::page_content_json(entry))
			.collect();
		if let Err(error) = store_page_rows(&state.pool, chapter_id, &rows, compatible).await {
			if had_previous { let _ = tokio::fs::rename(&previous, &blob_dir).await; }
			return Err(error);
		}
		let _ = tokio::fs::remove_dir_all(previous).await;
	} else {
		let handle = state.get_handle(manga.source_id).await?;
		let pages = handle
			.get_page_list(manga_from_row(&manga), chapter_from_row(&chapter))
			.await?;
		let contents = materialize_image_pages(state, &handle, chapter_id, &pages).await?;
		let rows: Vec<serde_json::Value> = contents
			.iter()
			.map(|content| serde_json::json!({ "content": content }))
			.collect();
		if let Err(error) = store_page_rows(&state.pool, chapter_id, &rows, None).await {
			let blob_dir = state.config.page_blobs_dir().join(chapter_id.to_string());
			let previous = blob_dir.with_extension("previous");
			let _ = tokio::fs::remove_dir_all(&blob_dir).await;
			let _ = tokio::fs::rename(previous, blob_dir).await;
			return Err(error);
		}
		let _ = tokio::fs::remove_dir_all(state.config.page_blobs_dir().join(chapter_id.to_string()).with_extension("previous")).await;
	}
	let stored: Vec<PageRow> = sqlx::query_as(
		"SELECT idx, content, width, height, dimensions_checked FROM page WHERE chapter_id = ? ORDER BY idx ASC",
	)
	.bind(chapter_id)
	.fetch_all(&state.pool)
	.await?;
	crate::cache::publish_chapter(state, chapter_id).await?;
	let _ = crate::cache::enforce_limit(state).await;
	Ok(stored)
}

/// Detects cached actor-materialized pages whose bytes were intentionally discarded after a
/// finished download. Callers must hold the chapter read lease, then upgrade to its write lease
/// and recheck before refreshing.
pub async fn has_missing_materialized_page(state: &Arc<AppState>, chapter_id: i64, pages: &[PageRow]) -> ApiResult<bool> {
	for page in pages {
		let stored: serde_json::Value = serde_json::from_str(&page.content)?;
		let Some(name) = stored.get("content").and_then(|content| content.get("Image")).and_then(serde_json::Value::as_str) else { continue; };
		let path = state.config.page_blobs_dir().join(chapter_id.to_string()).join(name);
		match tokio::fs::try_exists(path).await {
			Ok(false) => return Ok(true),
			Ok(true) => {},
			Err(error) => return Err(ApiError::internal(format!("check materialized page: {error}"))),
		}
	}
	Ok(false)
}

/// Rewrites a chapter's page rows wholesale: delete and re-insert, writing back page_count and divina compatibility
async fn store_page_rows(pool: &SqlitePool, chapter_id: i64, rows: &[serde_json::Value], compatible: Option<bool>) -> ApiResult<()> {
	let mut tx = crate::db::begin_write(pool).await?;
	sqlx::query("DELETE FROM page WHERE chapter_id = ?")
		.bind(chapter_id)
		.execute(&mut *tx)
		.await?;
	for (index, stored) in rows.iter().enumerate() {
		sqlx::query(
			"INSERT INTO page (chapter_id, idx, content, width, height, dimensions_checked)
			 VALUES (?, ?, ?, NULL, NULL, 0)",
		)
		.bind(chapter_id)
		.bind(index as i64)
		.bind(serde_json::to_string(stored)?)
		.execute(&mut *tx)
		.await?;
	}
	crate::store::chapter::set_page_info(&mut tx, chapter_id, rows.len() as i64, compatible).await?;
	tx.commit().await?;
	Ok(())
}

/// Image page materialization: an RID is valid only in the current actor session, so once the bytes land in a blob
/// file the JSON stores just the file name ({"Image": "<idx>.png"}) — the only form that still resolves after a
/// restart or actor rebuild. Any page's byte fetch failing fails the whole chapter, and the blob directory's next wholesale rewrite clears the half-done state
async fn materialize_image_pages(
	state: &Arc<AppState>,
	handle: &SourceHandle,
	chapter_id: i64,
	pages: &[aidoku::Page],
) -> ApiResult<Vec<serde_json::Value>> {
	let dir = state.config.page_blobs_dir().join(chapter_id.to_string());
	let staging = dir.with_extension("staging");
	let previous = dir.with_extension("previous");
	let _ = tokio::fs::remove_dir_all(&staging).await;
	let _ = tokio::fs::remove_dir_all(&previous).await;
	tokio::fs::create_dir_all(&staging).await
		.map_err(|e| ApiError::internal(format!("create staged page blob dir: {e}")))?;
	let built = async {
		let mut contents = Vec::with_capacity(pages.len());
		for (index, page) in pages.iter().enumerate() {
			let mut content = serde_json::to_value(&page.content)?;
			if let Some(rid) = content.get("Image").and_then(serde_json::Value::as_i64) {
				let bytes = handle.take_page_image(rid as i32).await?;
				let name = format!("{index}.png");
				tokio::fs::write(staging.join(&name), &bytes).await
					.map_err(|e| ApiError::internal(format!("write page blob: {e}")))?;
				content = serde_json::json!({"Image": name});
			}
			contents.push(content);
		}
		Ok::<_, ApiError>(contents)
	}.await;
	let contents = match built {
		Ok(contents) => contents,
		Err(error) => { let _ = tokio::fs::remove_dir_all(&staging).await; return Err(error); }
	};
	let had_previous = tokio::fs::try_exists(&dir).await.unwrap_or(false);
	if had_previous { tokio::fs::rename(&dir, &previous).await.map_err(|e| ApiError::internal(format!("stage old page blobs: {e}")))?; }
	if let Err(error) = tokio::fs::rename(&staging, &dir).await {
		if had_previous { let _ = tokio::fs::rename(&previous, &dir).await; }
		let _ = tokio::fs::remove_dir_all(&staging).await;
		return Err(ApiError::internal(format!("publish page blobs: {error}")));
	}
	Ok(contents)
}

/// Reads the bytes of a materialized Image page: blob file names are only ever written by load_pages (<idx>.png),
/// but the name is still validated as a single path component against traversal
pub async fn page_image_blob(state: &Arc<AppState>, chapter_id: i64, name: &str) -> ApiResult<Vec<u8>> {
	if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') {
		return Err(ApiError::bad_request("invalid page blob name"));
	}
	let path = state
		.config
		.page_blobs_dir()
		.join(chapter_id.to_string())
		.join(name);
	tokio::fs::read(&path)
		.await
		.map_err(|_| ApiError::not_found("page blob not found"))
}

/// Bounded response-body read: a header-declared length over the cap fails fast; compressed/unannounced lengths are
/// stopped by streaming accumulation (the repo::fetch_capped pattern). max = 0 means unlimited
pub(crate) async fn read_body(response: reqwest::Response, max: u64) -> ApiResult<(Vec<u8>, Option<String>)> {
	let mime = response
		.headers()
		.get(reqwest::header::CONTENT_TYPE)
		.and_then(|v| v.to_str().ok())
		.map(str::to_string);
	let too_large = || ApiError::bad_gateway(format!("upstream body exceeds the {max} byte limit"));
	if max > 0
		&& let Some(len) = response.content_length()
		&& len > max
	{
		return Err(too_large());
	}
	let mut response = response;
	let mut bytes = Vec::new();
	while let Some(chunk) = response
		.chunk()
		.await
		.map_err(|e| ApiError::bad_gateway(format!("read upstream body failed: {e}")))?
	{
		if max > 0 && bytes.len() as u64 + chunk.len() as u64 > max {
			return Err(too_large());
		}
		bytes.extend_from_slice(&chunk);
	}
	Ok((bytes, mime))
}

pub(crate) fn fetch_err(e: web::FetchError) -> ApiError {
	if let web::FetchError::Refused(refused) = &e {
		return ApiError::refused(&refused.0);
	}
	ApiError::bad_gateway(format!("upstream request failed: {e}"))
}

/// A page the web has: an address of its own, or a file in a chapter's zip
pub async fn fetch_page(state: &Arc<AppState>, source_id: i64, content: &serde_json::Value) -> ApiResult<(Vec<u8>, String)> {
	use serde_json::Value;
	let parts = |kind: &str| content.get(kind).and_then(Value::as_array).map(|a| (a.first().and_then(Value::as_str), a.get(1)));
	match (parts("Url"), parts("Zip")) {
		(Some((Some(url), context)), _) => {
			let context: Option<PageContext> = match context {
				Some(value) if !value.is_null() => Some(serde_json::from_value(value.clone())?),
				_ => None,
			};
			let (bytes, mime) = fetch_page_image(state, source_id, url, context).await?;
			Ok((bytes, mime.unwrap_or_else(|| "application/octet-stream".into())))
		}
		(_, Some((Some(url), Some(Value::String(entry))))) => {
			let (zip, _) = http_get(state, source_id, url).await?;
			Ok((zip_entry(&zip, entry, state.config.net_body_max_mb * 1024 * 1024)?, crate::internal::local::image_mime(entry).to_string()))
		}
		_ => Err(ApiError::bad_request("unknown page content")),
	}
}

/// `max` is what a page may have on its own: what a zip says of its entries' sizes is up to who made it
fn zip_entry(zip_bytes: &[u8], entry_path: &str, max: u64) -> ApiResult<Vec<u8>> {
	let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
		.map_err(|e| ApiError::bad_gateway(format!("invalid zip archive: {e}")))?;
	let entry = archive
		.by_name(entry_path)
		.map_err(|_| ApiError::not_found("zip entry not found"))?;
	let size = entry.size();
	read_capped(entry, size, max).map_err(|e| ApiError::bad_gateway(format!("read zip entry failed: {e}")))
}

/// A bare GET without the source's image_request transformation. Every caller is a zip page: a whole-chapter
/// archive is a single large body, so it takes the dedicated higher net_zip_body_max_mb cap instead of the page-image cap
async fn http_get(
	state: &Arc<AppState>,
	source_id: i64,
	url: &str,
) -> ApiResult<(Vec<u8>, Option<String>)> {
	let max = state.config.net_zip_body_max_mb * 1024 * 1024;
	let url = reqwest::Url::parse(url).map_err(|_| ApiError::bad_request("invalid upstream url"))?;
	let handle = state.get_handle(source_id).await?;
	let accept_language = handle.accept_language();
	let response = state
		.web
		.get(&url, Some(accept_language.as_str()), &handle.reach())
		.await
		.map_err(fetch_err)?;
	read_body(response, max).await
}

/// The complete result of an image fetch: bytes plus status and headers, which process_*_image needs to build the ImageResponse
pub struct RemoteImage {
	pub bytes: Vec<u8>,
	pub mime: Option<String>,
	pub status: u16,
	pub response_headers: Vec<(String, String)>,
	pub request_headers: Vec<(String, String)>,
}

/// The largest first allocation for what somebody else says is so large
const FIRST_MAX: u64 = 4 * 1024 * 1024;

/// Everything there is to read, when it isn't more than `max`. `size` is what it's said to be
pub(crate) fn read_capped(from: impl std::io::Read, size: u64, max: u64) -> std::io::Result<Vec<u8>> {
	let too_large = || std::io::Error::new(std::io::ErrorKind::InvalidData, format!("larger than {max} bytes"));
	if size > max {
		return Err(too_large());
	}
	let mut out = Vec::with_capacity(size.min(FIRST_MAX) as usize);
	std::io::Read::read_to_end(&mut from.take(max + 1), &mut out)?;
	if out.len() as u64 > max {
		return Err(too_large());
	}
	Ok(out)
}

fn flatten_headers(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
	let mut flat: Vec<(String, String)> = headers
		.iter()
		.filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_string())))
		.collect();
	flat.sort();
	flat.dedup();
	flat
}

/// Fetches an image per the source's capabilities: with image_request, send the request from the source-given spec; otherwise a bare GET
pub async fn fetch_remote(
	state: &Arc<AppState>,
	source_id: i64,
	url: &str,
	context: Option<PageContext>,
) -> ApiResult<RemoteImage> {
	let handle = state.get_handle(source_id).await?;
	let accept_language = handle.accept_language();
	if !handle.features().image_request {
		let parsed = reqwest::Url::parse(url).map_err(|_| ApiError::bad_request("invalid upstream url"))?;
		let response = state
			.web
			.get(&parsed, Some(accept_language.as_str()), &handle.reach())
			.await
			.map_err(fetch_err)?;
		let status = response.status().as_u16();
		let response_headers = flatten_headers(response.headers());
		let (bytes, mime) = read_body(response, state.config.net_body_max_mb * 1024 * 1024).await?;
		return Ok(RemoteImage {
			bytes,
			mime,
			status,
			response_headers,
			request_headers: Vec::new(),
		});
	}
	let spec = handle.get_image_request(url.to_string(), context).await?;
	let spec_url =
		reqwest::Url::parse(&spec.url).map_err(|_| ApiError::bad_request("invalid image url"))?;
	let mut builder = state
		.web
		.request(
			spec.method.into(),
			&spec_url,
			&spec.headers,
			Some(accept_language.as_str()),
			&handle.reach(),
		)
		.map_err(fetch_err)?;
	if let Some(body) = &spec.body {
		builder = builder.body(body.clone());
	}
	let response = builder.send().await.map_err(|e| fetch_err(e.into()))?;
	if !response.status().is_success() {
		return Err(ApiError::bad_gateway(format!(
			"upstream returned status {}",
			response.status()
		)));
	}
	let status = response.status().as_u16();
	let response_headers = flatten_headers(response.headers());
	let (bytes, mime) = read_body(response, state.config.net_body_max_mb * 1024 * 1024).await?;
	Ok(RemoteImage {
		bytes,
		mime,
		status,
		response_headers,
		request_headers: spec.headers,
	})
}

/// Processor output is uniformly encoded as PNG (lossless, and the source-side decode chain already exists)
const PROCESSED_MIME: &str = "image/png";

/// Page-image fetch: after fetch_remote, run it through the source's page_image_processor when present
async fn fetch_page_image(
	state: &Arc<AppState>,
	source_id: i64,
	url: &str,
	context: Option<PageContext>,
) -> ApiResult<(Vec<u8>, Option<String>)> {
	let handle = state.get_handle(source_id).await?;
	if !handle.features().page_image_processor {
		let image = fetch_remote(state, source_id, url, context).await?;
		return Ok((image.bytes, image.mime));
	}
	let image = fetch_remote(state, source_id, url, context.clone()).await?;
	let bytes = handle
		.process_page_image(process_input(image, url), context)
		.await?;
	Ok((bytes, Some(PROCESSED_MIME.into())))
}

/// Cover fetch: same as above, through cover_image_processor
pub async fn fetch_cover_image(
	state: &Arc<AppState>,
	source_id: i64,
	url: &str,
) -> ApiResult<(Vec<u8>, Option<String>)> {
	let handle = state.get_handle(source_id).await?;
	if !handle.features().cover_image_processor {
		let image = fetch_remote(state, source_id, url, None).await?;
		return Ok((image.bytes, image.mime));
	}
	let image = fetch_remote(state, source_id, url, None).await?;
	let bytes = handle.process_cover_image(process_input(image, url)).await?;
	Ok((bytes, Some(PROCESSED_MIME.into())))
}

fn process_input(image: RemoteImage, url: &str) -> aidoku_wasm::ProcessImageInput {
	aidoku_wasm::ProcessImageInput {
		bytes: image.bytes,
		url: url.to_string(),
		status: image.status,
		response_headers: image.response_headers,
		request_headers: image.request_headers,
	}
}

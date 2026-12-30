use crate::config::Config;
use crate::error::{ApiError, ApiResult};
use crate::source::web::Web;
use aidoku_wasm::{
	CookieSink, DefaultValue, DefaultsSink, SourceConfig, SourceHandle,
};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{RwLock, Semaphore, mpsc};


pub struct SourceEntry {
	pub handle: Arc<SourceHandle>,
	/// Time of the last get_handle hit; the criterion for idle eviction
	last_used: std::sync::Mutex<std::time::Instant>,
}

impl SourceEntry {
	fn new(handle: Arc<SourceHandle>) -> Self {
		Self {
			handle,
			last_used: std::sync::Mutex::new(std::time::Instant::now()),
		}
	}

	fn touch(&self) {
		*self.last_used.lock().expect("last_used lock") = std::time::Instant::now();
	}

	fn idle_for(&self, now: std::time::Instant) -> std::time::Duration {
		now.saturating_duration_since(*self.last_used.lock().expect("last_used lock"))
	}
}

pub struct AppState {
	pub pool: SqlitePool,
	pub config: Config,
	pub sources: RwLock<HashMap<i64, SourceEntry>>,
	pub call_semaphore: Arc<Semaphore>,
	pub defaults_tx: mpsc::UnboundedSender<DefaultsWrite>,
	pub cookie_tx: mpsc::UnboundedSender<CookieWrite>,
	pub web: Web,
	/// LRU of local-source CBZ handles (pages are extracted on demand; reopening an archive means re-reading the central directory)
	pub local_zip: Arc<crate::internal::local::ZipCache>,
	// Injected once during build_app assembly, after AppState::new (the manager depends back on state)
	pub downloads: tokio::sync::OnceCell<Arc<crate::download::DownloadManager>>,
	pub tasks: tokio::sync::OnceCell<Arc<crate::task::TaskManager>>,
	/// Readers, materializers and packagers hold a read lease; cache clearing holds the write lease.
	pub chapter_cache_gate: RwLock<()>,
	/// Per-chapter operations serialize refresh, image reads and whole-chapter packaging without
	/// blocking unrelated chapters behind one slow source.
	chapter_cache_locks: tokio::sync::Mutex<HashMap<i64, std::sync::Weak<RwLock<()>>>>,
	chapter_cache_builds: tokio::sync::Mutex<HashMap<i64, std::sync::Weak<tokio::sync::Mutex<()>>>>,
	/// Only one LRU collector may make decisions against the persistent byte total at a time.
	chapter_cache_collect: tokio::sync::Mutex<()>,
}

pub struct DefaultsWrite {
	pub source_key: String,
	pub key: String,
	pub value: DefaultValue,
}

/// defaults.set fires synchronously on the actor thread; this only posts to the channel, persistence is batched to the DB by the writer task
pub struct ChanDefaultsSink {
	tx: mpsc::UnboundedSender<DefaultsWrite>,
}

impl DefaultsSink for ChanDefaultsSink {
	fn set(&self, source_key: &str, key: &str, value: &DefaultValue) {
		let write = DefaultsWrite {
			source_key: source_key.to_string(),
			key: key.to_string(),
			value: value.clone(),
		};
		if self.tx.send(write).is_err() {
			tracing::warn!(source = source_key, key, "defaults writer channel closed, value dropped");
		}
	}
}

pub struct CookieWrite {
	pub source_key: String,
	pub domain: String,
	pub name: String,
	/// None means delete this cookie
	pub value: Option<String>,
}

/// CookieJar fires synchronously on the actor thread; this only posts to the channel, persistence is batched to the DB by the writer task
pub struct ChanCookieSink {
	tx: mpsc::UnboundedSender<CookieWrite>,
	source_key: String,
}

impl CookieSink for ChanCookieSink {
	fn set(&self, domain: &str, name: &str, value: Option<&str>) {
		let write = CookieWrite {
			source_key: self.source_key.clone(),
			domain: domain.to_string(),
			name: name.to_string(),
			value: value.map(str::to_string),
		};
		if self.tx.send(write).is_err() {
			tracing::warn!(source = %self.source_key, domain, name, "cookie writer channel closed, value dropped");
		}
	}
}

pub async fn load_defaults(pool: &SqlitePool, source_id: i64) -> ApiResult<HashMap<String, DefaultValue>> {
	let rows: Vec<(String, String)> =
		sqlx::query_as("SELECT key, value FROM source_setting WHERE source_id = ?")
			.bind(source_id)
			.fetch_all(pool)
			.await?;
	let mut defaults = HashMap::new();
	for (key, raw) in rows {
		match serde_json::from_str::<DefaultValue>(&raw) {
			Ok(value) => {
				defaults.insert(key, value);
			}
			Err(e) => tracing::warn!(source_id, key, "skip unparsable source_setting: {e}"),
		}
	}
	Ok(defaults)
}

/// Backfills an instance's cookie jar: domain → (name → value)
pub async fn load_cookies(
	pool: &SqlitePool,
	source_id: i64,
) -> ApiResult<HashMap<String, HashMap<String, String>>> {
	let rows: Vec<(String, String, String)> =
		sqlx::query_as("SELECT domain, name, value FROM source_cookie WHERE source_id = ?")
			.bind(source_id)
			.fetch_all(pool)
			.await?;
	let mut cookies: HashMap<String, HashMap<String, String>> = HashMap::new();
	for (domain, name, value) in rows {
		cookies.entry(domain).or_default().insert(name, value);
	}
	Ok(cookies)
}

/// The columns of a source row needed to assemble an instance's startup config (key, wasm_path, kind, enabled, languages, config)
type SourceConfigRow = (
	String,
	String,
	String,
	bool,
	sqlx::types::Json<Vec<String>>,
	Option<String>,
);

impl AppState {
	pub fn new(
		pool: SqlitePool,
		config: Config,
		defaults_tx: mpsc::UnboundedSender<DefaultsWrite>,
		cookie_tx: mpsc::UnboundedSender<CookieWrite>,
	) -> Result<Arc<Self>, reqwest::Error> {
		let call_concurrency = config.call_concurrency;
		let web = Web::new(config.user_agent.clone())?;
		Ok(Arc::new(Self {
			pool,
			config,
			sources: RwLock::new(HashMap::new()),
			call_semaphore: Arc::new(Semaphore::new(call_concurrency)),
			defaults_tx,
			cookie_tx,
			web,
			local_zip: Arc::new(crate::internal::local::ZipCache::new()),
			downloads: tokio::sync::OnceCell::new(),
			tasks: tokio::sync::OnceCell::new(),
			chapter_cache_gate: RwLock::new(()),
			chapter_cache_locks: tokio::sync::Mutex::new(HashMap::new()),
			chapter_cache_builds: tokio::sync::Mutex::new(HashMap::new()),
			chapter_cache_collect: tokio::sync::Mutex::new(()),
		}))
	}

	/// build_app finishes assembly before the router serves, so it is necessarily in place by then
	pub fn downloads(&self) -> Arc<crate::download::DownloadManager> {
		self.downloads
			.get()
			.expect("download manager installed")
			.clone()
	}

	pub fn tasks(&self) -> Arc<crate::task::TaskManager> {
		self.tasks.get().expect("task manager installed").clone()
	}

	async fn local_setting(&self, source_id: i64, key: &str) -> ApiResult<Option<DefaultValue>> {
		let raw: Option<String> = sqlx::query_scalar("SELECT value FROM source_setting WHERE source_id = ? AND key = ?")
			.bind(source_id)
			.bind(key)
			.fetch_optional(&self.pool)
			.await?;
		Ok(raw.and_then(|raw| serde_json::from_str(&raw).ok()))
	}

	/// The folders a local source reads
	pub async fn local_dirs(&self, source_id: i64) -> ApiResult<Vec<std::path::PathBuf>> {
		let Some(DefaultValue::StringArray(dirs)) = self.local_setting(source_id, "paths").await? else {
			return Ok(Vec::new());
		};
		Ok(dirs.into_iter().filter(|dir| !dir.trim().is_empty()).map(std::path::PathBuf::from).collect())
	}

	/// The name of the folder whose archives are books of their own, not chapters of one
	pub async fn local_oneshots_dir(&self, source_id: i64) -> ApiResult<Option<String>> {
		let Some(DefaultValue::String(name)) = self.local_setting(source_id, "oneshotsDir").await? else {
			return Ok(None);
		};
		let name = name.trim().to_string();
		Ok((!name.is_empty()).then_some(name))
	}

	/// What a path mustn't have in it to be read, in small letters: it's compared with a lowered path
	pub async fn local_exclusions(&self, source_id: i64) -> ApiResult<Vec<String>> {
		let Some(DefaultValue::StringArray(exclusions)) = self.local_setting(source_id, "exclusions").await? else {
			return Ok(Vec::new());
		};
		Ok(exclusions
			.into_iter()
			.map(|exclusion| exclusion.trim().to_lowercase())
			.filter(|exclusion| !exclusion.is_empty())
			.collect())
	}

	async fn local_switch(&self, source_id: i64, key: &str, fallback: bool) -> ApiResult<bool> {
		Ok(match self.local_setting(source_id, key).await? {
			Some(DefaultValue::Bool(on)) => on,
			_ => fallback,
		})
	}

	pub async fn local_force_modified_time(&self, source_id: i64) -> ApiResult<bool> {
		self.local_switch(source_id, "forceModifiedTime", false).await
	}

	pub async fn local_analyze_pages(&self, source_id: i64) -> ApiResult<bool> {
		self.local_switch(source_id, "analyzePages", true).await
	}

	pub async fn local_analyze_metadata(&self, source_id: i64) -> ApiResult<bool> {
		self.local_switch(source_id, "analyzeMetadata", true).await
	}

	/// Kicks the instance out of the registry after unload/repackage; while an in-flight call holds an Arc, it exits naturally when the refcount drops to zero
	pub async fn evict_source(&self, source_id: i64) {
		let entry = self.sources.write().await.remove(&source_id);
		if let Some(entry) = entry
			&& let Ok(handle) = Arc::try_unwrap(entry.handle)
		{
			handle.shutdown().await;
		}
	}

	/// One pass of idle eviction: removes instances whose last_used exceeds max_idle from the registry. Idleness
	/// is re-checked under the write lock before removal (get_handle touches under the read lock, so the re-check
	/// always sees the fresh value); try_unwrap/shutdown happen outside the lock
	pub async fn evict_idle_sources(&self, max_idle: std::time::Duration) -> usize {
		let now = std::time::Instant::now();
		let candidates: Vec<i64> = self
			.sources
			.read()
			.await
			.iter()
			.filter(|(_, entry)| entry.idle_for(now) >= max_idle)
			.map(|(source_id, _)| *source_id)
			.collect();
		let mut evicted = 0;
		for source_id in candidates {
			let entry = {
				let mut registry = self.sources.write().await;
				match registry.get(&source_id) {
					Some(entry) if entry.idle_for(now) >= max_idle => registry.remove(&source_id),
					_ => None,
				}
			};
			let Some(entry) = entry else { continue };
			// Same as evict_source: while an in-flight call holds an Arc, it exits naturally when the refcount drops to zero
			if let Ok(handle) = Arc::try_unwrap(entry.handle) {
				handle.shutdown().await;
			}
			evicted += 1;
		}
		evicted
	}

	/// Assembles an instance's startup config from the source row + source_setting + source_cookie;
	/// also converts manifest config.maximumParallelRequests into the per-source call admission cap
	async fn source_config(&self, source_id: i64) -> ApiResult<(SourceConfig, Option<Arc<Semaphore>>)> {
		let row: Option<SourceConfigRow> =
			sqlx::query_as("SELECT key, wasm_path, kind, enabled, languages, config FROM source WHERE id = ?")
				.bind(source_id)
				.fetch_optional(&self.pool)
				.await?;
		let Some((key, wasm_path, kind, enabled, languages, source_manifest_config)) = row else {
			return Err(ApiError::not_found("source not found"));
		};
		// A folder has no wasm payload, so any capability that needs an instance gets 501 unsupported
		if kind == crate::model::SOURCE_KIND_LOCAL {
			return Err(ApiError::unsupported_501("feature not supported by source"));
		}
		if !enabled {
			return Err(ApiError::source_disabled(&key));
		}
		let call_limit = source_call_limit(source_manifest_config.as_deref()).map(Semaphore::new);
		let defaults = load_defaults(&self.pool, source_id).await?;
		let cookies = load_cookies(&self.pool, source_id).await?;
		let accept_language =
			aidoku_wasm::default_accept_language(&preferred_languages(&defaults, &languages.0));
		let mut config = SourceConfig::new(&key, &wasm_path);
		config.limits = self.config.wasm_limits();
		config.defaults = defaults;
		config.cookies = cookies;
		config.reach = crate::server_state::reach(&self.pool, source_id).await?;
		config.user_agent = self.config.user_agent.clone();
		config.accept_language = accept_language;
		config.sink = Arc::new(ChanDefaultsSink {
			tx: self.defaults_tx.clone(),
		});
		config.cookie_sink = Arc::new(ChanCookieSink {
			tx: self.cookie_tx.clone(),
			source_key: key.clone(),
		});
		Ok((config, call_limit.map(Arc::new)))
	}

	/// Lazy loading: when the registry has no entry, spin up the instance from the source row + source_setting
	pub async fn get_handle(self: &Arc<Self>, source_id: i64) -> ApiResult<Arc<SourceHandle>> {
		if let Some(entry) = self.sources.read().await.get(&source_id)
			&& entry.handle.is_alive()
		{
			// A hit refreshes last_used; stamped under the read lock, so the sweeper's write-lock re-check always sees the fresh value
			entry.touch();
			return Ok(entry.handle.clone());
		}
		let (config, call_limit) = self.source_config(source_id).await?;
		let (handle, _) =
			SourceHandle::spawn_with_source_limit(config, self.call_semaphore.clone(), call_limit).await?;
		let handle = Arc::new(handle);
		let mut registry = self.sources.write().await;
		match registry.entry(source_id) {
			std::collections::hash_map::Entry::Occupied(mut e) if !e.get().handle.is_alive() => {
				e.insert(SourceEntry::new(handle.clone()));
				Ok(handle)
			}
			std::collections::hash_map::Entry::Occupied(e) => {
				// Concurrent lazy-load collision: keep the first arrival and drop the later instance outright (dropping the Arc exits the actor thread)
				Ok(e.get().handle.clone())
			}
			std::collections::hash_map::Entry::Vacant(v) => {
				v.insert(SourceEntry::new(handle.clone()));
				Ok(handle)
			}
		}
	}

	pub async fn chapter_cache_lock(&self, chapter_id: i64) -> Arc<RwLock<()>> {
		let mut locks = self.chapter_cache_locks.lock().await;
		if let Some(lock) = locks.get(&chapter_id).and_then(std::sync::Weak::upgrade) {
			return lock;
		}
		locks.retain(|_, lock| lock.strong_count() > 0);
		let lock = Arc::new(RwLock::new(()));
		locks.insert(chapter_id, Arc::downgrade(&lock));
		lock
	}

	pub async fn chapter_cache_build_lock(&self, chapter_id: i64) -> Arc<tokio::sync::Mutex<()>> {
		let mut locks = self.chapter_cache_builds.lock().await;
		if let Some(lock) = locks.get(&chapter_id).and_then(std::sync::Weak::upgrade) {
			return lock;
		}
		locks.retain(|_, lock| lock.strong_count() > 0);
		let lock = Arc::new(tokio::sync::Mutex::new(()));
		locks.insert(chapter_id, Arc::downgrade(&lock));
		lock
	}

	pub fn try_chapter_cache_collect(&self) -> Option<tokio::sync::MutexGuard<'_, ()>> {
		self.chapter_cache_collect.try_lock().ok()
	}
}

/// Wake granularity of the idle sweep; thresholds default to half an hour, so minute-level drift is imperceptible
pub const IDLE_SWEEP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// Periodic sweep: evicts source instances idle past max_idle from the registry (WASM linear memory only grows,
/// so eviction is the only way to return an instance's memory to the OS)
pub async fn run_idle_eviction(
	state: Arc<AppState>,
	max_idle: std::time::Duration,
	sweep_interval: std::time::Duration,
) {
	let mut ticker = tokio::time::interval(sweep_interval);
	// interval's first tick completes immediately; the first sweep waits a full period
	ticker.tick().await;
	loop {
		ticker.tick().await;
		let evicted = state.evict_idle_sources(max_idle).await;
		if evicted > 0 {
			tracing::info!(evicted, "evicted idle source instances");
		}
	}
}

/// Background writer: batch-upserts defaults changes posted by the sink into source_setting
pub async fn run_defaults_writer(pool: SqlitePool, mut rx: mpsc::UnboundedReceiver<DefaultsWrite>) {
	while let Some(first) = rx.recv().await {
		let mut batch = vec![first];
		while batch.len() < 64 {
			match rx.try_recv() {
				Ok(write) => batch.push(write),
				Err(_) => break,
			}
		}
		let result: Result<(), sqlx::Error> = async {
			let mut tx = crate::db::begin_write(&pool).await?;
			for write in batch {
				let source_id: Option<(i64,)> = sqlx::query_as("SELECT id FROM source WHERE key = ?")
					.bind(&write.source_key)
					.fetch_optional(&mut *tx)
					.await?;
				let Some((source_id,)) = source_id else {
					tracing::warn!(source = write.source_key, "defaults write for unknown source, dropped");
					continue;
				};
				let value = serde_json::to_string(&write.value)
					.map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
				sqlx::query(
					"INSERT INTO source_setting (source_id, key, value) VALUES (?, ?, ?)
					 ON CONFLICT (source_id, key) DO UPDATE SET value = excluded.value",
				)
				.bind(source_id)
				.bind(&write.key)
				.bind(value)
				.execute(&mut *tx)
				.await?;
			}
			tx.commit().await
		}
		.await;
		if let Err(e) = result {
			tracing::warn!("defaults writer batch failed: {e}");
		}
	}
}

/// Language source for Accept-Language: for multi-language sources prefer the seeded `languages`/`language`
/// source settings (user-editable entries created by `source/mod.rs:seed_source_defaults`); only fall back to
/// the manifest's language list when absent. Aidoku uses the device locale; the server has no device state,
/// so the source language setting is the closest substitute.
fn preferred_languages(
	defaults: &HashMap<String, DefaultValue>,
	manifest: &[String],
) -> Vec<String> {
	if let Some(DefaultValue::StringArray(langs)) = defaults.get("languages")
		&& !langs.is_empty()
	{
		return langs.to_vec();
	}
	if let Some(DefaultValue::String(lang)) = defaults.get("language")
		&& !lang.is_empty()
	{
		return vec![lang.to_string()];
	}
	manifest.to_vec()
}

/// Converts maximumParallelRequests into the per-source concurrency cap: honored when declared, at least 1
/// (Aidoku takes max(1, min(config, default)), matching the floor semantics after stacking with the global cap);
/// undeclared/invalid → None, only the global cap applies
fn source_call_limit(manifest_config: Option<&str>) -> Option<usize> {
	let value: serde_json::Value = serde_json::from_str(manifest_config?).ok()?;
	let n = value.get("maximumParallelRequests")?.as_i64()?;
	Some(n.max(1) as usize)
}

/// Background writer: batch-upserts/deletes cookie changes posted by the sink into source_cookie
pub async fn run_cookie_writer(pool: SqlitePool, mut rx: mpsc::UnboundedReceiver<CookieWrite>) {
	while let Some(first) = rx.recv().await {
		let mut batch = vec![first];
		while batch.len() < 64 {
			match rx.try_recv() {
				Ok(write) => batch.push(write),
				Err(_) => break,
			}
		}
		let result: Result<(), sqlx::Error> = async {
			let mut tx = crate::db::begin_write(&pool).await?;
			for write in batch {
				let source_id: Option<(i64,)> = sqlx::query_as("SELECT id FROM source WHERE key = ?")
					.bind(&write.source_key)
					.fetch_optional(&mut *tx)
					.await?;
				let Some((source_id,)) = source_id else {
					tracing::warn!(source = write.source_key, "cookie write for unknown source, dropped");
					continue;
				};
				match write.value {
					Some(value) => {
						sqlx::query(
							"INSERT INTO source_cookie (source_id, domain, name, value) VALUES (?, ?, ?, ?)
							 ON CONFLICT (source_id, domain, name) DO UPDATE SET value = excluded.value",
						)
						.bind(source_id)
						.bind(&write.domain)
						.bind(&write.name)
						.bind(value)
						.execute(&mut *tx)
						.await?;
					}
					None => {
						sqlx::query(
							"DELETE FROM source_cookie WHERE source_id = ? AND domain = ? AND name = ?",
						)
						.bind(source_id)
						.bind(&write.domain)
						.bind(&write.name)
						.execute(&mut *tx)
						.await?;
					}
				}
			}
			tx.commit().await
		}
		.await;
		if let Err(e) = result {
			tracing::warn!("cookie writer batch failed: {e}");
		}
	}
}

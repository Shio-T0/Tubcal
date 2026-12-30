use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
	/// Sources and pages wait here
	pub config_dir: PathBuf,
	pub database_url: String,
	pub covers_dir: PathBuf,
	pub downloads_dir: PathBuf,
	pub call_concurrency: usize,
	pub cover_cache_max: usize,
	/// Bytes of page lists and pages a source made itself; the least recently read go first
	pub chapter_cache_max_bytes: i64,
	pub user_agent: String,
	pub download_concurrency: usize,
	/// Scheduled refresh interval (hours) for source repo indexes; 0 = off, manual refresh only
	pub repo_refresh_interval_hours: u64,
	/// Idle-eviction threshold (minutes) for source instances; <= 0 disables the sweeper
	pub source_idle_evict_minutes: i64,
	pub wasm_memory_max_mb: u64,
	pub wasm_fuel: u64,
	pub wasm_call_timeout_secs: u64,
	/// Response body cap (MiB) for source endpoints: shared by the wasm net host and server-side fetches (covers/pages); 0 = unlimited
	pub net_body_max_mb: u64,
	/// Response body cap (MiB) for whole-chapter zip archives: a chapter packs N pages into one body, so it needs several times the per-image cap
	pub net_zip_body_max_mb: u64,
	/// Background task worker count; tasks of one local source still serialize regardless of pool size
	pub task_pool_size: usize,
	/// Scheduled local scan interval (seconds); 0 = the scheduler is off
	pub local_scan_secs: u64,
	/// Enqueue a local scan of every instance at boot
	pub local_scan_on_startup: bool,
}

impl Default for Config {
	fn default() -> Self {
		Self {
			config_dir: PathBuf::new(),
			database_url: String::new(),
			covers_dir: PathBuf::new(),
			downloads_dir: PathBuf::new(),
			call_concurrency: 8,
			cover_cache_max: 2048,
			chapter_cache_max_bytes: 256 * 1024 * 1024,
			user_agent: aidoku_wasm::DEFAULT_USER_AGENT.into(),
			download_concurrency: 3,
			repo_refresh_interval_hours: 1,
			source_idle_evict_minutes: 30,
			wasm_memory_max_mb: 128,
			wasm_fuel: 10_000_000_000,
			wasm_call_timeout_secs: 60,
			net_body_max_mb: 32,
			net_zip_body_max_mb: 128,
			task_pool_size: 2,
			local_scan_secs: 0,
			local_scan_on_startup: false,
		}
	}
}

impl Config {
	/// The source package directory is pinned under config_dir, not configurable
	pub(crate) fn sources_dir(&self) -> PathBuf {
		self.config_dir.join("sources")
	}

	/// Blob directory for page images materialized from PageContent::Image (<chapter_id>/<idx>.png), likewise pinned
	pub(crate) fn page_blobs_dir(&self) -> PathBuf {
		self.config_dir.join("page-blobs")
	}

	/// Assembles the instance limits passed to the wasm runtime; the sleep/net/js tiers are not configurable
	pub(crate) fn wasm_limits(&self) -> aidoku_wasm::Limits {
		aidoku_wasm::Limits {
			memory_max: self.wasm_memory_max_mb * 1024 * 1024,
			fuel: self.wasm_fuel,
			call_timeout: std::time::Duration::from_secs(self.wasm_call_timeout_secs),
			net_body_max: self.net_body_max_mb * 1024 * 1024,
			..aidoku_wasm::Limits::default()
		}
	}
}

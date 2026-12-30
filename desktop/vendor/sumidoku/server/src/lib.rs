//! Sumidoku's sources, cut down for Tubcal's Read (../../README.md): what's left finds manga in
//! Aidoku sources and in folders, reads its pages and downloads its chapters. Nothing listens on
//! a port: `build_app` gives a router, and Read asks it directly.

mod api;
mod cache;
pub mod config;
mod db;
mod download;
pub mod error;
mod internal;
mod model;
mod server_state;
mod source;
mod state;
mod store;
mod task;
#[cfg(test)]
mod tests;

/// The one reader there is: `download` and `chapter_user` rows belong to it (migration 0001 makes it)
const USER_ID: i64 = 1;

use crate::config::Config;
use crate::error::Error;
use axum::Router;

pub async fn build_app(config: Config) -> Result<Router, Error> {
	for dir in [&config.covers_dir, &config.downloads_dir, &config.sources_dir(), &config.page_blobs_dir()] {
		std::fs::create_dir_all(dir)?;
	}
	let pool = db::create_pool(&config.database_url).await?;
	let (defaults_tx, defaults_rx) = tokio::sync::mpsc::unbounded_channel();
	tokio::spawn(state::run_defaults_writer(pool.clone(), defaults_rx));
	let (cookie_tx, cookie_rx) = tokio::sync::mpsc::unbounded_channel();
	tokio::spawn(state::run_cookie_writer(pool.clone(), cookie_rx));
	let state = state::AppState::new(pool, config, defaults_tx, cookie_tx)?;
	{
		let state = state.clone();
		tokio::spawn(async move {
			if let Err(error) = cache::reconcile_all(&state).await {
				tracing::warn!("startup chapter cache reconciliation failed: {}", error.message());
			}
			let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
			loop {
				interval.tick().await;
				if let Err(error) = cache::enforce_limit(&state).await {
					tracing::warn!("chapter cache sweep failed: {}", error.message());
				}
			}
		});
	}
	let downloads = download::DownloadManager::new(&state);
	assert!(state.downloads.set(downloads.clone()).is_ok());
	let tasks = task::TaskManager::new(&state);
	assert!(state.tasks.set(tasks.clone()).is_ok());
	// A task left running by the previous process goes back to pending before the dispatcher starts
	tasks.recover().await?;
	internal::local::scan::register_handlers(&tasks).await;
	tokio::spawn(tasks.run());
	internal::local::scan::enqueue_startup_scan(&state)
		.await
		.map_err(|e| Error::Local(e.message().to_string()))?;
	tokio::spawn(internal::local::scan::run_scheduler(state.clone()));
	downloads.recover().await;
	tokio::spawn(downloads.run());
	if state.config.repo_refresh_interval_hours > 0 {
		tokio::spawn(source::repo::run_periodic_refresh(
			state.clone(),
			state.config.repo_refresh_interval_hours,
		));
	}
	if state.config.source_idle_evict_minutes > 0 {
		let max_idle = std::time::Duration::from_secs(state.config.source_idle_evict_minutes as u64 * 60);
		tokio::spawn(state::run_idle_eviction(state.clone(), max_idle, state::IDLE_SWEEP_INTERVAL));
	}
	Ok(api::router(state))
}

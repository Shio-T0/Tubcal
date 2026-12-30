//! What the server remembers for itself, in a table of its own.

use crate::error::ApiResult;
use aidoku_wasm::reach::Reach;
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};
use std::collections::BTreeMap;

pub(crate) const LOCAL_LAST_SCAN_AT: &str = "local.last_scan_at";

async fn text<'a>(db: impl SqliteExecutor<'a>, key: &str) -> ApiResult<Option<String>> {
	Ok(sqlx::query_scalar("SELECT value FROM server_state WHERE key = ?").bind(key).fetch_optional(db).await?)
}

async fn set_text<'a>(db: impl SqliteExecutor<'a>, key: &str, value: &str) -> ApiResult<()> {
	sqlx::query(
		"INSERT INTO server_state (key, value) VALUES (?, ?)
		 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
	)
	.bind(key)
	.bind(value)
	.execute(db)
	.await?;
	Ok(())
}

pub(crate) async fn time(pool: &SqlitePool, key: &str) -> ApiResult<Option<i64>> {
	Ok(text(pool, key).await?.and_then(|raw| raw.parse().ok()))
}

pub(crate) async fn set_time(pool: &SqlitePool, key: &str, at: i64) -> ApiResult<()> {
	set_text(pool, key, &at.to_string()).await
}

// What's remembered of a source goes with it (`forget_source`): SQLite gives its number to another one

/// The addresses typed into a source's settings, by the setting. Not what the source wrote there itself
type Typed = BTreeMap<String, Vec<String>>;

fn reach_key(source_id: i64) -> String {
	format!("source.{source_id}.reach")
}

async fn typed<'a>(db: impl SqliteExecutor<'a>, source_id: i64) -> ApiResult<Typed> {
	let kept = text(db, &reach_key(source_id)).await?;
	Ok(kept.and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default())
}

/// The hosts on your own network that a source may ask: the ones you typed for it
pub(crate) async fn reach(pool: &SqlitePool, source_id: i64) -> ApiResult<Reach> {
	let typed = typed(pool, source_id).await?;
	Ok(Reach::typed(typed.values().flatten().map(String::as_str)))
}

/// You typed this into one of its settings; what was typed there before no longer counts
pub(crate) async fn set_typed(db: &mut SqliteConnection, source_id: i64, setting: &str, words: &[&str]) -> ApiResult<()> {
	let mut all = typed(&mut *db, source_id).await?;
	let hosts = Reach::typed(words.iter().copied()).words();
	let before = if hosts.is_empty() { all.remove(setting) } else { all.insert(setting.to_string(), hosts.clone()) };
	if before.unwrap_or_default() == hosts {
		return Ok(());
	}
	set_text(db, &reach_key(source_id), &serde_json::to_string(&all)?).await
}

fn list_key(source_id: i64) -> String {
	format!("source.{source_id}.list")
}

/// The address of the list a source came from
pub(crate) async fn list_of(db: &mut SqliteConnection, source_id: i64) -> ApiResult<Option<String>> {
	if let Some(url) = text(&mut *db, &list_key(source_id)).await? {
		return Ok(Some(url));
	}
	// one from before this was kept
	Ok(sqlx::query_scalar("SELECT r.url FROM source s JOIN source_repo r ON r.id = s.repo_id WHERE s.id = ?")
		.bind(source_id)
		.fetch_optional(db)
		.await?)
}

pub(crate) async fn set_list(db: &mut SqliteConnection, source_id: i64, url: &str) -> ApiResult<()> {
	set_text(db, &list_key(source_id), url).await
}

pub(crate) async fn forget_reach(db: &mut SqliteConnection, source_id: i64) -> ApiResult<()> {
	sqlx::query("DELETE FROM server_state WHERE key = ?").bind(reach_key(source_id)).execute(db).await?;
	Ok(())
}

pub(crate) async fn forget_source(db: &mut SqliteConnection, source_id: i64) -> ApiResult<()> {
	forget_reach(db, source_id).await?;
	sqlx::query("DELETE FROM server_state WHERE key = ?").bind(list_key(source_id)).execute(db).await?;
	Ok(())
}

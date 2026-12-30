use crate::error::{ApiError, ApiResult};
use crate::source::{fetch_cover_image, manga_row};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

const DEFAULT_MIME: &str = "image/jpeg";

/// Local-source covers are user-owned files at original resolution (a cover.* sidecar or a chapter's first
/// page), far larger than any display slot; cap the longest edge — the cached artifact is the downscaled JPEG
const LOCAL_COVER_MAX_EDGE: u32 = 600;
/// Freshness alone cannot prove cached bytes came through the local downsample pipeline.
const LOCAL_COVER_CACHE_VARIANT: &str = "local-longest-edge-600-v1";

#[derive(Debug, Deserialize)]
pub struct ImageQuery {
	pub url: String,
}

/// A source image host's hotlink protection (Referer etc.) can only be satisfied by the server per the source's
/// declaration, so a direct <img> always gets 403; this takes the same fetch_cover_image as the details-page cover:
/// a source-declared cover processor returns processed bytes (an encrypted image host is otherwise ciphertext the
/// browser cannot decode). Not cached — browse/home covers are numerous and rarely reused
pub async fn get_source_image(
	State(state): State<Arc<AppState>>,
	Path(id): Path<i64>,
	Query(query): Query<ImageQuery>,
) -> ApiResult<Response> {
	let parsed = reqwest::Url::parse(&query.url).map_err(|_| ApiError::bad_request("invalid image url"))?;
	if !matches!(parsed.scheme(), "http" | "https") {
		return Err(ApiError::bad_request("unsupported image url scheme"));
	}
	let (bytes, mime) = fetch_cover_image(&state, id, &query.url).await?;
	let mime = mime.unwrap_or_else(|| DEFAULT_MIME.into());
	Ok(bytes_response(bytes, &mime))
}

pub async fn get_cover(State(state): State<Arc<AppState>>, Path(id): Path<i64>) -> ApiResult<Response> {
	let manga = manga_row(&state.pool, id).await?;
	let is_local = crate::source::source_is_local(&state.pool, manga.source_id).await?;
	let cache_variant = is_local.then_some(LOCAL_COVER_CACHE_VARIANT);
	let covers_dir = state.config.covers_dir.clone();
	let cache_path = covers_dir.join(id.to_string());
	if let Some((bytes, mime)) = read_fresh_cache(&cache_path, manga.last_fetched_at, cache_variant).await {
		return Ok(bytes_response(bytes, &mime));
	}
	let (bytes, mime) = if is_local {
		let (bytes, mime) = crate::internal::local::resolve_cover(
			&state.local_dirs(manga.source_id).await?,
			&state.local_zip,
			&manga.key,
			&state.local_exclusions(manga.source_id).await?,
		)
		.await?
		.ok_or_else(|| ApiError::not_found("cover not available"))?;
		// Decode+resize is CPU-heavy work, moved to a blocking thread; an image
		// within the cap or an undecodable image passes through at its original bytes
		let (resized, original) = tokio::task::spawn_blocking(move || {
			let resized = crate::source::downsample::downsample_jpeg(&bytes, LOCAL_COVER_MAX_EDGE);
			(resized, bytes)
		})
		.await
		.map_err(|e| ApiError::internal(format!("cover downsample task failed: {e}")))?;
		match resized {
			Some(jpeg) => (jpeg, "image/jpeg".into()),
			None => (original, mime),
		}
	} else {
		let Some(url) = manga.cover_url.clone() else {
			return Err(ApiError::not_found("cover not available"));
		};
		let (bytes, mime) = fetch_cover_image(&state, manga.source_id, &url).await?;
		(bytes, mime.unwrap_or_else(|| DEFAULT_MIME.into()))
	};
	match write_cache(&covers_dir, id, &bytes, &mime, cache_variant).await {
		Ok(()) => {
			let max = state.config.cover_cache_max;
			let _ = tokio::task::spawn_blocking(move || evict_over_cap(&covers_dir, max)).await;
		}
		Err(e) => tracing::warn!(manga_id = id, "cover cache write failed: {e}"),
	}
	Ok(bytes_response(bytes, &mime))
}

pub(crate) fn bytes_response(bytes: Vec<u8>, mime: &str) -> Response {
	([(header::CONTENT_TYPE, mime.to_string())], bytes).into_response()
}

/// Deletes the body and its sidecars together; missing files are not an error when nothing was cached yet
pub(crate) async fn invalidate_cache(covers_dir: &FsPath, id: i64) {
	let cache_path = covers_dir.join(id.to_string());
	let _ = tokio::fs::remove_file(sidecar_path(&cache_path)).await;
	let _ = tokio::fs::remove_file(variant_path(&cache_path)).await;
	let _ = tokio::fs::remove_file(cache_path).await;
}

fn sidecar_path(cache_path: &FsPath) -> PathBuf {
	cache_path.with_file_name(format!("{}.content-type", cache_path.file_name().unwrap_or_default().to_string_lossy()))
}

fn variant_path(cache_path: &FsPath) -> PathBuf {
	cache_path.with_file_name(format!("{}.variant", cache_path.file_name().unwrap_or_default().to_string_lossy()))
}

/// Cache-hit condition: the file exists and the manga details were not re-fetched after the cache write (last_fetched_at <= mtime)
async fn read_fresh_cache(
	cache_path: &FsPath,
	last_fetched_at: Option<i64>,
	required_variant: Option<&str>,
) -> Option<(Vec<u8>, String)> {
	let metadata = tokio::fs::metadata(cache_path).await.ok()?;
	let mtime = metadata
		.modified()
		.ok()?
		.duration_since(std::time::UNIX_EPOCH)
		.ok()?
		.as_secs() as i64;
	if let Some(fetched) = last_fetched_at
		&& fetched > mtime
	{
		return None;
	}
	if let Some(expected) = required_variant {
		let actual = tokio::fs::read_to_string(variant_path(cache_path)).await.ok()?;
		if actual.trim() != expected {
			return None;
		}
	}
	let bytes = tokio::fs::read(cache_path).await.ok()?;
	// The eviction order is mtime, so a hit moves the cover to the young end; the new mtime is still
	// at or after last_fetched_at, so freshness is unchanged
	touch(cache_path).await;
	let mime = tokio::fs::read_to_string(sidecar_path(cache_path))
		.await
		.ok()
		.map(|s| s.trim().to_string())
		.filter(|s| !s.is_empty())
		.unwrap_or_else(|| DEFAULT_MIME.into());
	Some((bytes, mime))
}

/// Writes tmp first then renames, so a concurrent read never sees a half-written cache
async fn write_cache(
	covers_dir: &FsPath,
	id: i64,
	bytes: &[u8],
	mime: &str,
	variant: Option<&str>,
) -> std::io::Result<()> {
	let tmp = covers_dir.join(format!(".{id}.tmp"));
	tokio::fs::write(&tmp, bytes).await?;
	tokio::fs::rename(&tmp, covers_dir.join(id.to_string())).await?;
	let tmp = covers_dir.join(format!(".{id}.content-type.tmp"));
	tokio::fs::write(&tmp, mime).await?;
	tokio::fs::rename(&tmp, covers_dir.join(format!("{id}.content-type"))).await?;
	if let Some(variant) = variant {
		let tmp = covers_dir.join(format!(".{id}.variant.tmp"));
		tokio::fs::write(&tmp, variant).await?;
		tokio::fs::rename(&tmp, covers_dir.join(format!("{id}.variant"))).await?;
	}
	Ok(())
}

/// LRU over mtime (a cache hit touches it): when the cache file count exceeds the cap, delete the least recently
/// used first, sidecars included
fn evict_over_cap(covers_dir: &FsPath, max: usize) {
	let mut entries: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
	let Ok(read_dir) = std::fs::read_dir(covers_dir) else {
		return;
	};
	for entry in read_dir.flatten() {
		let name = entry.file_name();
		// Only count the cover bodies (file name is a bare manga id); sidecars and tmp files are handled along with their body
		if name.to_str().and_then(|n| n.parse::<i64>().ok()).is_none() {
			continue;
		}
		let Ok(metadata) = entry.metadata() else {
			continue;
		};
		let Ok(mtime) = metadata.modified() else {
			continue;
		};
		entries.push((entry.path(), mtime));
	}
	if entries.len() <= max {
		return;
	}
	entries.sort_by_key(|(_, mtime)| *mtime);
	let excess = entries.len() - max;
	for (path, _) in entries.into_iter().take(excess) {
		let _ = std::fs::remove_file(sidecar_path(&path));
		let _ = std::fs::remove_file(variant_path(&path));
		let _ = std::fs::remove_file(path);
	}
}

/// Best effort: a cover that cannot be touched only loses its recency, never its bytes
async fn touch(path: &FsPath) {
	let path = path.to_path_buf();
	let _ = tokio::task::spawn_blocking(move || {
		std::fs::File::options().write(true).open(&path).and_then(|file| file.set_modified(std::time::SystemTime::now()))
	})
	.await;
}


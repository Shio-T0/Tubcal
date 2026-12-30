use crate::error::ApiResult;
use crate::model::PageRow;
use image::ImageReader;
use sqlx::SqlitePool;
use std::io::Cursor;

/// How many leading bytes to read when measuring image dimensions. Most image headers (IHDR, SOF, etc.)
/// fit comfortably inside this window; only pathological headers (e.g. very large JPEG EXIF) fall back to a full read.
pub(crate) const DIMENSION_HEAD_BYTES: usize = 64 * 1024;

pub struct PageDimensionUpdate {
	idx: i64,
	content: String,
	width: Option<i64>,
	height: Option<i64>,
}

impl PageDimensionUpdate {
	pub fn new(row: &PageRow, dimensions: Option<(i64, i64)>) -> Self {
		let (width, height) = match dimensions {
			Some((width, height)) => (Some(width), Some(height)),
			None => (None, None),
		};
		Self {
			idx: row.idx,
			content: row.content.clone(),
			width,
			height,
		}
	}
}

pub fn image_dimensions(bytes: &[u8]) -> Option<(i64, i64)> {
	let (width, height) = ImageReader::new(Cursor::new(bytes))
		.with_guessed_format()
		.ok()?
		.into_dimensions()
		.ok()?;
	Some((i64::from(width), i64::from(height)))
}

/// Measures dimensions from a head read, falling back to a full read only when the head is inconclusive
/// and was truncated at the head-bytes limit. A failed head read still attempts the full read so transient
/// errors stay retryable while valid-but-short files avoid the second IO.
///
/// Returns:
/// - `Some(Some(dims))`: bytes were read and dimensions parsed.
/// - `Some(None)`: bytes were read but are not a valid image; the row should be marked checked with nulls.
/// - `None`: no bytes could be read; the caller should skip the row so it stays retryable.
pub async fn measure_with_fallback<Fut>(
	head: ApiResult<Vec<u8>>,
	full: impl FnOnce() -> Fut,
) -> Option<Option<(i64, i64)>>
where
	Fut: std::future::Future<Output = ApiResult<Vec<u8>>>,
{
	match head {
		Ok(head) => {
			if let Some(dims) = image_dimensions(&head) {
				return Some(Some(dims));
			}
			if head.len() >= DIMENSION_HEAD_BYTES {
				match full().await {
					Ok(full) => Some(image_dimensions(&full)),
					Err(_) => None,
				}
			} else {
				Some(None)
			}
		}
		Err(_) => match full().await {
			Ok(full) => Some(image_dimensions(&full)),
			Err(_) => None,
		},
	}
}

pub async fn persist_downloaded(pool: &SqlitePool, chapter_id: i64, updates: &[PageDimensionUpdate]) -> ApiResult<()> {
	persist_with_guard(pool, chapter_id, updates, false).await
}

/// Read-path counterpart of persist_downloaded: the reader's page endpoint already holds the
/// image bytes, so it backfills dimensions for rows never measured before. The
/// dimensions_checked = 0 guard keeps a reader-side probe from ever overwriting the download
/// path's authoritative values.
pub async fn persist_measured(pool: &SqlitePool, chapter_id: i64, updates: &[PageDimensionUpdate]) -> ApiResult<()> {
	persist_with_guard(pool, chapter_id, updates, true).await
}

async fn persist_with_guard(
	pool: &SqlitePool,
	chapter_id: i64,
	updates: &[PageDimensionUpdate],
	only_unchecked: bool,
) -> ApiResult<()> {
	if updates.is_empty() {
		return Ok(());
	}
	let mut tx = crate::db::begin_write(pool).await?;
	for update in updates {
		// A refresh can replace a row while its old bytes are being read; the content guard keeps the old measurement off the new page.
		// The download path overwrites stale checked values, so it does not require dimensions_checked = 0.
		let sql = if only_unchecked {
			"UPDATE page SET width = ?, height = ?, dimensions_checked = 1
			 WHERE chapter_id = ? AND idx = ? AND content = ? AND dimensions_checked = 0"
		} else {
			"UPDATE page SET width = ?, height = ?, dimensions_checked = 1
			 WHERE chapter_id = ? AND idx = ? AND content = ?"
		};
		sqlx::query(sql)
			.bind(update.width)
			.bind(update.height)
			.bind(chapter_id)
			.bind(update.idx)
			.bind(&update.content)
			.execute(&mut *tx)
			.await?;
	}
	tx.commit().await?;
	Ok(())
}

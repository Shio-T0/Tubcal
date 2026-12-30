//! Writes to `chapter_user`: here only the downloaded flag of each chapter.

use sqlx::SqliteConnection;

use crate::error::ApiResult;

pub(crate) async fn set_downloaded(conn: &mut SqliteConnection, chapter_id: i64, user_id: i64, downloaded: bool) -> ApiResult<()> {
	sqlx::query(
		"INSERT INTO chapter_user (chapter_id, user_id, is_downloaded) VALUES (?, ?, ?)
		 ON CONFLICT (chapter_id, user_id) DO UPDATE SET is_downloaded = excluded.is_downloaded",
	)
	.bind(chapter_id)
	.bind(user_id)
	.bind(downloaded)
	.execute(conn)
	.await?;
	Ok(())
}

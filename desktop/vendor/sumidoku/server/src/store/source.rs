//! Deletes from `source`, which cascade to its manga, chapters and downloads.

use sqlx::SqliteConnection;

use crate::error::ApiResult;

pub async fn delete(conn: &mut SqliteConnection, id: i64) -> ApiResult<()> {
	crate::server_state::forget_source(conn, id).await?;
	sqlx::query("DELETE FROM source WHERE id = ?").bind(id).execute(conn).await?;
	Ok(())
}

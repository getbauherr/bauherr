use chrono::{DateTime, Utc};
use sqlx::PgExecutor;

/// Marks the first time a repository was connected to the Product; later calls change nothing.
pub async fn mark_connected(
    db: impl PgExecutor<'_>,
    product: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE products SET connected_at = $2, updated_at = now() WHERE id = $1 AND connected_at IS NULL",
    )
    .bind(product)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

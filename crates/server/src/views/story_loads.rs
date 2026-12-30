//! What the request story reads beside the Ticket: forge comments and the Product (`loadComments` and
//! `loadProduct` of `core/views/request-story.ts`).

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgExecutor};

/// A comment on the forge issue; `author` and `body` may be missing on the forge.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub(super) struct ForgeComment {
    pub author: Option<String>,
    pub body: Option<String>,
    pub at: DateTime<Utc>,
}

/// The comments of the issue `repo#number`, oldest first.
pub(super) async fn load_forge_comments(
    db: impl PgExecutor<'_>,
    workspace: i64,
    repo: &str,
    number: i64,
) -> sqlx::Result<Vec<ForgeComment>> {
    sqlx::query_as(
        "SELECT c.author, c.body, c.forge_created_at AS at FROM mirror_comments c \
         JOIN mirror_items i ON i.id = c.item_id \
         WHERE i.workspace_id = $1 AND i.repo = $2 AND i.number = $3 AND c.forge_created_at IS NOT NULL \
         ORDER BY c.forge_created_at, c.id",
    )
    .bind(workspace)
    .bind(repo)
    .bind(number)
    .fetch_all(db)
    .await
}

/// The name and staging address of the Product of a record; empty when there is none.
pub(super) async fn load_product(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<(String, Option<String>)> {
    let found: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT p.name, p.staging_url FROM products p JOIN records r ON r.product_id = p.id WHERE r.id = $1",
    )
    .bind(record_id)
    .fetch_optional(db)
    .await?;
    Ok(found.unwrap_or_default())
}

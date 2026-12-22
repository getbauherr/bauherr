//! Which Workspace and Product a request belongs to, so a handler can ask `auth::access::may_open_request`.

use sqlx::{FromRow, PgExecutor};

#[derive(Debug, Clone, Copy, PartialEq, Eq, FromRow)]
pub struct RequestScope {
    pub workspace: i64,
    pub product: i64,
}

/// The Workspace and Product of a record, `None` when there is no such record.
pub async fn request_scope(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Option<RequestScope>> {
    sqlx::query_as(
        "SELECT workspace_id AS workspace, product_id AS product FROM records WHERE id = $1",
    )
    .bind(record_id)
    .fetch_optional(db)
    .await
}

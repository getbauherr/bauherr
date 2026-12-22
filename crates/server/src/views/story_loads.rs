//! What the request story reads beside the Ticket: forge comments (`loadComments` and `loadProduct` of
//! `core/views/request-story.ts`), the files of request comments (the SQL half of `commentsOf` in
//! `core/requests/comments.ts`) and the release a Ticket went live in (`liveVersionOf` of
//! `core/releases/live.ts`). The last two are borrowed: the requests and releases areas replace them.

use bauherr_core::releases::run_steps::{Step, StepId};
use bauherr_core::requests::{CommentFileRow, CommentFileView};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use crate::api::iso;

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

#[derive(FromRow)]
struct FileRecord {
    id: i64,
    message_id: i64,
    conversation_id: i64,
    name: String,
    content_type: String,
}

/// The files attached to the messages of the conversations of the record.
pub(super) async fn load_comment_files(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Vec<CommentFileRow>> {
    let rows: Vec<FileRecord> = sqlx::query_as(
        "SELECT f.id, f.message_id, f.conversation_id, f.name, f.content_type \
         FROM conversation_files f JOIN conversations c ON c.id = f.conversation_id \
         WHERE c.record_id = $1 AND f.message_id IS NOT NULL ORDER BY f.id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| CommentFileRow {
            message_id: row.message_id,
            file: CommentFileView {
                id: row.id,
                conversation_id: row.conversation_id,
                name: row.name,
                content_type: row.content_type,
            },
        })
        .collect())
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

/// The release a Ticket went live in: its version, the link to its notes and when they were published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct LiveVersion {
    pub version: String,
    pub notes: Option<String>,
    pub at: String,
}

/// The newest release that published the Ticket. `at` is the epoch when the publish step has no time.
pub(super) async fn live_version_of(
    db: impl PgExecutor<'_>,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<Option<LiveVersion>> {
    let found: Option<(String, Json<Vec<Step>>)> = sqlx::query_as(
        "SELECT version, steps FROM product_releases \
         WHERE workspace_id = $1 AND tickets @> $2::jsonb \
           AND steps @> '[{\"id\": \"publish\", \"status\": \"done\"}]'::jsonb \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(workspace)
    .bind(serde_json::json!([{ "recordId": record_id }]))
    .fetch_optional(db)
    .await?;
    Ok(found.map(|(version, steps)| {
        let published = steps.0.iter().find(|step| step.id == StepId::Publish);
        LiveVersion {
            version,
            notes: published.and_then(|step| step.link.clone()),
            at: published
                .and_then(|step| step.at.clone())
                .unwrap_or_else(|| iso(DateTime::UNIX_EPOCH)),
        }
    }))
}

use bauherr_forge::ForgeKind;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};

use super::{Result, WriteError};

/// The record a write is made for and the mirrored issue or pull request it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub record_id: i64,
    pub item_id: i64,
}

/// A Product, for a write that belongs to no record. It goes to the Product's first repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductTarget {
    pub workspace: i64,
    pub product: i64,
}

#[derive(FromRow)]
pub(super) struct ProductRow {
    #[sqlx(rename = "source_id")]
    pub source: i64,
    pub repo: String,
    #[sqlx(rename = "connection_id")]
    pub connection: i64,
    pub connection_kind: String,
    pub product_name: String,
    pub product_state: String,
}

#[derive(FromRow)]
pub(super) struct WriteRow {
    #[sqlx(rename = "workspace_id")]
    pub workspace: i64,
    #[sqlx(rename = "product_id")]
    pub product: i64,
    #[sqlx(rename = "source_id")]
    pub source: i64,
    pub repo: String,
    pub number: i64,
    pub kind: String,
    #[sqlx(rename = "connection_id")]
    pub connection: i64,
    pub connection_kind: String,
    pub product_name: String,
    pub product_state: String,
    pub status_comment_id: Option<String>,
    pub status_comment_hash: Option<String>,
}

pub(super) fn forge_kind(connection_kind: &str) -> ForgeKind {
    if connection_kind == "gitlab" {
        ForgeKind::Gitlab
    } else {
        ForgeKind::Github
    }
}

pub(super) async fn load_product_row(
    db: impl PgExecutor<'_>,
    target: ProductTarget,
) -> Result<ProductRow> {
    let row: Option<ProductRow> = sqlx::query_as(
        "SELECT s.id AS source_id, s.repo, s.connection_id, c.kind AS connection_kind,
           p.name AS product_name, p.state AS product_state
         FROM products p
         JOIN ticket_sources s ON s.product_id = p.id
         JOIN connections c ON c.id = s.connection_id
         WHERE p.id = $1 AND p.workspace_id = $2
         ORDER BY s.id LIMIT 1",
    )
    .bind(target.product)
    .bind(target.workspace)
    .fetch_optional(db)
    .await?;
    row.ok_or_else(|| {
        WriteError::TargetNotFound(format!(
            "Product {} has no repository in this Workspace: connect one first.",
            target.product
        ))
    })
}

pub(super) async fn load_write_row(db: impl PgExecutor<'_>, target: Target) -> Result<WriteRow> {
    let row: Option<WriteRow> = sqlx::query_as(
        "SELECT i.workspace_id, i.product_id, i.source_id, i.repo, i.number::bigint AS number, i.kind,
           s.connection_id, c.kind AS connection_kind, p.name AS product_name,
           p.state AS product_state, r.status_comment_id, r.status_comment_hash
         FROM mirror_items i
         JOIN records r ON r.id = $1 AND r.product_id = i.product_id
         JOIN products p ON p.id = i.product_id
         JOIN ticket_sources s ON s.id = i.source_id
         JOIN connections c ON c.id = s.connection_id
         WHERE i.id = $2",
    )
    .bind(target.record_id)
    .bind(target.item_id)
    .fetch_optional(db)
    .await?;
    row.ok_or_else(|| {
        WriteError::TargetNotFound(format!(
            "Item {} of record {} does not exist: pass the record and an item of its Product.",
            target.item_id, target.record_id
        ))
    })
}

fn like_escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        if matches!(letter, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(letter);
    }
    escaped
}

/// The newest mirrored issue of the source whose body ends with `reference`.
pub(super) async fn find_issue_by_reference(
    db: impl PgExecutor<'_>,
    source: i64,
    reference: &str,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT number::bigint FROM mirror_items
         WHERE source_id = $1 AND kind = 'issue' AND gone_at IS NULL
           AND rtrim(body, E' \\t\\r\\n') LIKE $2
         ORDER BY number DESC LIMIT 1",
    )
    .bind(source)
    .bind(format!("%{}", like_escaped(reference)))
    .fetch_optional(db)
    .await
}

pub(super) async fn save_labels(
    db: impl PgExecutor<'_>,
    item: i64,
    labels: &[String],
) -> sqlx::Result<()> {
    sqlx::query("UPDATE mirror_items SET labels = $2, updated_at = now() WHERE id = $1")
        .bind(item)
        .bind(Json(labels))
        .execute(db)
        .await?;
    Ok(())
}

/// `state` is `closed` or `merged`.
pub(super) async fn save_closed(
    db: impl PgExecutor<'_>,
    item: i64,
    state: &str,
    at: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE mirror_items SET state = $2, forge_closed_at = $3, updated_at = now() WHERE id = $1",
    )
    .bind(item)
    .bind(state)
    .bind(at)
    .execute(db)
    .await?;
    Ok(())
}

pub(super) async fn save_reopened(db: impl PgExecutor<'_>, item: i64) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE mirror_items SET state = 'open', forge_closed_at = NULL, updated_at = now() WHERE id = $1",
    )
    .bind(item)
    .execute(db)
    .await?;
    Ok(())
}

pub(super) async fn save_status_comment(
    db: impl PgExecutor<'_>,
    record: i64,
    comment: &str,
    hash: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE records SET status_comment_id = $2, status_comment_hash = $3, updated_at = now()
         WHERE id = $1",
    )
    .bind(record)
    .bind(comment)
    .bind(hash)
    .execute(db)
    .await?;
    Ok(())
}

pub(super) async fn save_head(
    db: impl PgExecutor<'_>,
    item: i64,
    head_sha: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE mirror_items SET head_sha = $2, updated_at = now() WHERE id = $1")
        .bind(item)
        .bind(head_sha)
        .execute(db)
        .await?;
    Ok(())
}

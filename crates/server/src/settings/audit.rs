use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};

use super::Result;

pub const WORKSPACE_DELETE: &str = "workspace:delete";
pub const WORKSPACE_RESTORE: &str = "workspace:restore";
pub const WORKSPACE_PURGE: &str = "workspace:purge";

const AUDIT_LIMIT: i64 = 200;

/// Writes one audit row. `workspace` is `None` for rows that must outlive the Workspace.
pub async fn touch(
    db: impl PgExecutor<'_>,
    workspace: Option<i64>,
    kind: &str,
    actor: &str,
    at: DateTime<Utc>,
    detail: &Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO human_touches (workspace_id, kind, actor, at, detail, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $4, $4)",
    )
    .bind(workspace)
    .bind(kind)
    .bind(actor)
    .bind(at)
    .bind(Json(detail))
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct AuditRow {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub kind: String,
    pub actor: String,
}

fn like_word(word: &str) -> String {
    let escaped = word
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// The last 200 audit rows of a Workspace, newest first. `actor` keeps the rows whose actor contains
/// every word of the filter, case-insensitively.
pub async fn load_audit(
    db: impl PgExecutor<'_>,
    workspace: i64,
    actor: Option<&str>,
) -> Result<Vec<AuditRow>> {
    let words: Vec<String> = actor
        .unwrap_or_default()
        .split_whitespace()
        .map(like_word)
        .collect();
    Ok(sqlx::query_as(
        "SELECT id, at, kind, actor FROM human_touches
         WHERE workspace_id = $1 AND actor ILIKE ALL ($2::text[])
         ORDER BY created_at DESC, id DESC LIMIT $3",
    )
    .bind(workspace)
    .bind(&words)
    .bind(AUDIT_LIMIT)
    .fetch_all(db)
    .await?)
}

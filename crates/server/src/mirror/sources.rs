//! The ticket sources the Mirror polls, and where each poll stands.

use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgExecutor, Row};

use crate::api::iso;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    pub id: i64,
    pub workspace: i64,
    pub repo: String,
    pub product: i64,
    pub connection: i64,
    /// The forge time of the last issue change the poll reached.
    pub cursor: Option<DateTime<Utc>>,
    pub lookback_at: Option<DateTime<Utc>>,
    pub reconciled_at: Option<DateTime<Utc>>,
    /// When the first import finished; `None` while it runs.
    pub imported_at: Option<DateTime<Utc>>,
    pub facts_at: Option<DateTime<Utc>>,
}

impl FromRow<'_, PgRow> for SourceRow {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        let cursor: Option<String> = row.try_get("cursor")?;
        Ok(Self {
            id: row.try_get("id")?,
            workspace: row.try_get("workspace_id")?,
            repo: row.try_get("repo")?,
            product: row.try_get("product_id")?,
            connection: row.try_get("connection_id")?,
            cursor: cursor
                .and_then(|text| DateTime::parse_from_rfc3339(&text).ok())
                .map(|at| at.to_utc()),
            lookback_at: row.try_get("lookback_at")?,
            reconciled_at: row.try_get("reconciled_at")?,
            imported_at: row.try_get("imported_at")?,
            facts_at: row.try_get("facts_at")?,
        })
    }
}

/// What a finished poll writes; a `None` among the first four leaves the column as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourcePatch {
    pub cursor: Option<DateTime<Utc>>,
    pub lookback_at: Option<DateTime<Utc>>,
    pub reconciled_at: Option<DateTime<Utc>>,
    pub imported_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
}

/// Every ticket source of a Workspace that is not archived, by id.
pub async fn live_sources(db: impl PgExecutor<'_>) -> Result<Vec<SourceRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.id, s.workspace_id, s.repo, s.product_id, s.connection_id, s.cursor, s.lookback_at,
           s.reconciled_at, s.imported_at, s.facts_at
         FROM ticket_sources s
         JOIN workspaces w ON w.id = s.workspace_id AND w.archived_at IS NULL
         ORDER BY s.id",
    )
    .fetch_all(db)
    .await
}

pub async fn live_source(
    db: impl PgExecutor<'_>,
    id: i64,
) -> Result<Option<SourceRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.id, s.workspace_id, s.repo, s.product_id, s.connection_id, s.cursor, s.lookback_at,
           s.reconciled_at, s.imported_at, s.facts_at
         FROM ticket_sources s
         JOIN workspaces w ON w.id = s.workspace_id AND w.archived_at IS NULL
         WHERE s.id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn save_cursor(
    db: impl PgExecutor<'_>,
    id: i64,
    cursor: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE ticket_sources SET cursor = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(iso(cursor))
        .execute(db)
        .await?;
    Ok(())
}

/// Ends a poll of the source: `last_error` and `last_polled_at` are always written.
pub async fn finish_source(
    db: impl PgExecutor<'_>,
    id: i64,
    patch: &SourcePatch,
    polled_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE ticket_sources SET
           cursor = coalesce($2, cursor),
           lookback_at = coalesce($3, lookback_at),
           reconciled_at = coalesce($4, reconciled_at),
           imported_at = coalesce($5, imported_at),
           last_error = $6,
           last_polled_at = $7,
           updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(patch.cursor.map(iso))
    .bind(patch.lookback_at)
    .bind(patch.reconciled_at)
    .bind(patch.imported_at)
    .bind(&patch.error)
    .bind(polled_at)
    .execute(db)
    .await?;
    Ok(())
}

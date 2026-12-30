//! The Products of a Workspace as the memory page lists them.

use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MemoryProduct {
    pub id: i64,
    pub name: String,
    pub risk_areas: Vec<String>,
    pub repo: Option<String>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    name: String,
    risk_areas: Json<Vec<String>>,
    repo: Option<String>,
}

/// Every Product of the Workspace by name, with the repository of its first ticket source.
pub async fn memory_products(
    db: impl PgExecutor<'_>,
    workspace: i64,
) -> sqlx::Result<Vec<MemoryProduct>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id, p.name, p.risk_areas, \
           (SELECT s.repo FROM ticket_sources s WHERE s.product_id = p.id ORDER BY s.id LIMIT 1) AS repo \
         FROM products p WHERE p.workspace_id = $1 ORDER BY p.name, p.id",
    )
    .bind(workspace)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MemoryProduct {
            id: row.id,
            name: row.name,
            risk_areas: row.risk_areas.0,
            repo: row.repo,
        })
        .collect())
}

//! Open issues labelled `bauherr:someday` that intake leaves alone, per repository.

use bauherr_forge::ForgeKind;
use serde_json::{Map, Value};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};

pub const SOMEDAY: &str = "bauherr:someday";

#[derive(Debug, Clone, PartialEq)]
pub struct SomedayCount {
    pub product: i64,
    pub forge: ForgeKind,
    pub repo: String,
    pub config: Map<String, Value>,
    pub count: i64,
}

#[derive(FromRow)]
struct Row {
    product_id: i64,
    forge: String,
    repo: String,
    config: Json<Map<String, Value>>,
    held: i64,
}

/// Per Product and repository the open issues with the label and no Ticket, where the Product excludes
/// the label from intake.
pub async fn someday_counts(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: Option<i64>,
) -> sqlx::Result<Vec<SomedayCount>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id AS product_id, c.kind AS forge, i.repo, c.config, count(*) AS held \
         FROM mirror_items i \
         JOIN products p ON p.id = i.product_id \
         JOIN ticket_sources s ON s.id = i.source_id \
         JOIN connections c ON c.id = s.connection_id \
         LEFT JOIN records r ON r.workspace_id = i.workspace_id AND r.source_forge = c.kind \
           AND r.source_repo = i.repo AND r.source_number = i.number \
         WHERE i.workspace_id = $1 AND r.id IS NULL AND i.kind = 'issue' AND i.state = 'open' \
           AND i.gone_at IS NULL AND ($2::bigint IS NULL OR i.product_id = $2) \
           AND i.labels ? $3 AND p.intake_excluded_labels ? $3 \
         GROUP BY p.id, c.kind, i.repo, c.config ORDER BY p.id, i.repo",
    )
    .bind(workspace)
    .bind(product)
    .bind(SOMEDAY)
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            let forge = match row.forge.as_str() {
                "github" => ForgeKind::Github,
                "gitlab" => ForgeKind::Gitlab,
                other => {
                    return Err(sqlx::Error::Decode(
                        format!("unknown forge {other:?}").into(),
                    ));
                }
            };
            Ok(SomedayCount {
                product: row.product_id,
                forge,
                repo: row.repo,
                config: row.config.0,
                count: row.held,
            })
        })
        .collect()
}

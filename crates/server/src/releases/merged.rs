use bauherr_core::releases::ready::{is_breaking, is_visible};
use bauherr_core::views::iso::iso;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

/// A Ticket whose pull request is merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct MergedTicket {
    pub record_id: i64,
    pub number: i64,
    pub title: String,
    pub merged_at: String,
    /// Its result lists a change users see.
    pub visible: bool,
    pub breaking: bool,
    pub accepted_at: Option<String>,
}

#[derive(FromRow)]
struct Row {
    record_id: i64,
    source_number: i32,
    title: Option<String>,
    merged_at: DateTime<Utc>,
    data: Value,
    pr_title: Option<String>,
    pr_labels: Json<Value>,
    issue_labels: Option<Json<Value>>,
    accepted_at: Option<DateTime<Utc>>,
}

fn labels(value: Option<&Json<Value>>) -> Vec<String> {
    value
        .and_then(|labels| serde_json::from_value(labels.0.clone()).ok())
        .unwrap_or_default()
}

/// The merged Tickets of a ticket source, newest merge first.
pub async fn merged_tickets(
    db: impl PgExecutor<'_>,
    source: i64,
) -> sqlx::Result<Vec<MergedTicket>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT r.id AS record_id, r.source_number, t.title, i.forge_closed_at AS merged_at, r.data, \
           i.title AS pr_title, i.labels AS pr_labels, t.labels AS issue_labels, \
           (SELECT min(e.created_at) FROM events e \
             WHERE e.record_id = r.id AND e.type IN ('result.accepted', 'ticket.done-elsewhere')) AS accepted_at \
         FROM mirror_items i \
         JOIN records r ON r.workspace_id = i.workspace_id AND r.source_repo = i.repo AND r.pr = i.number \
         LEFT JOIN mirror_items t ON t.workspace_id = r.workspace_id AND t.repo = r.source_repo \
           AND t.number = r.source_number AND t.kind = 'issue' \
         WHERE i.source_id = $1 AND i.kind = 'pr' AND i.state = 'merged' AND i.gone_at IS NULL \
           AND i.forge_closed_at IS NOT NULL \
         ORDER BY i.forge_closed_at DESC, r.id DESC",
    )
    .bind(source)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut all = labels(Some(&row.pr_labels));
            all.extend(labels(row.issue_labels.as_ref()));
            MergedTicket {
                record_id: row.record_id,
                number: i64::from(row.source_number),
                title: row
                    .title
                    .unwrap_or_else(|| format!("#{}", row.source_number)),
                merged_at: iso(&row.merged_at),
                visible: is_visible(&row.data),
                breaking: is_breaking(row.pr_title.as_deref(), &all),
                accepted_at: row.accepted_at.as_ref().map(iso),
            }
        })
        .collect())
}

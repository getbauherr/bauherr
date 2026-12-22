use bauherr_core::releases::run_steps::{Step, StepId};
use bauherr_core::views::iso::iso;
use chrono::DateTime;
use serde::Serialize;
use sqlx::PgExecutor;
use sqlx::types::Json;
use ts_rs::TS;

/// The release a Ticket went live in: its version, the link to its notes and when they were published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct LiveVersion {
    pub version: String,
    pub notes: Option<String>,
    pub at: String,
}

/// The newest release that published the Ticket. `at` is the epoch when the publish step has no time.
pub async fn live_version_of(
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
                .unwrap_or_else(|| iso(&DateTime::UNIX_EPOCH)),
        }
    }))
}

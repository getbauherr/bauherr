//! What the connected agent sessions can take on.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use super::sql::ago_sql;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, FromRow, TS)]
#[ts(export)]
pub struct Capacity {
    pub builders: i64,
    pub reviewers: i64,
    pub slots: i64,
    pub busy: i64,
}

/// Sessions seen in the last two minutes: how many per role, their slots and the slots in use.
pub async fn capacity_of(
    db: impl PgExecutor<'_>,
    workspace: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Capacity> {
    sqlx::query_as(concat!(
        "SELECT count(*) FILTER (WHERE a.role = 'builder') AS builders, \
           count(*) FILTER (WHERE a.role = 'reviewer') AS reviewers, \
           coalesce(sum(a.capacity), 0)::bigint AS slots, \
           coalesce(sum(live.busy), 0)::bigint AS busy \
         FROM agent_sessions a \
         LEFT JOIN LATERAL ( \
           SELECT count(*) AS busy FROM stage_runs s \
           WHERE s.workspace_id = a.workspace_id AND s.leased_by = a.public_id AND s.status = 'claimed' \
             AND s.lease_expires_at > $2 \
         ) live ON true \
         WHERE a.workspace_id = $1 AND a.disconnected_at IS NULL AND a.last_seen_at >= ",
        ago_sql!("$2", "2 minutes")
    ))
    .bind(workspace)
    .bind(now)
    .fetch_one(db)
    .await
}

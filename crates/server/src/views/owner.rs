//! How many Tickets wait on the owner.

use chrono::{DateTime, Utc};
use sqlx::PgExecutor;

use super::sql::{live_run_sql, no_session_sql, stuck_sql};

/// Live, not parked Tickets that wait on the owner, are stuck, or wait on an agent no session will answer.
pub async fn waiting_on_owner(
    db: impl PgExecutor<'_>,
    workspace: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(concat!(
        "SELECT count(*) FROM records r \
         JOIN products p ON p.id = r.product_id \
         LEFT JOIN stage_runs s ON ",
        live_run_sql!(),
        " WHERE r.workspace_id = $1 AND r.parked IS NULL AND r.waiting_on <> 'nobody' \
           AND (r.waiting_on = 'owner' OR ",
        stuck_sql!(),
        " OR (r.waiting_on = 'agents' AND ",
        no_session_sql!("$2"),
        "))"
    ))
    .bind(workspace)
    .bind(now)
    .fetch_one(db)
    .await
}

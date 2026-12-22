//! How long Tickets stay in each stage.

use std::collections::HashMap;

use bauherr_core::events::Stage;
use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgExecutor};

use super::rows::RowFilter;
use super::sql::{entry_table, scope_sql};

#[derive(FromRow)]
struct MedianRow {
    stage: String,
    median: f64,
}

/// The median stay in seconds per stage of the stays that ended since `since`; the done stage has none.
pub async fn load_medians(
    db: impl PgExecutor<'_>,
    filter: &RowFilter,
    since: DateTime<Utc>,
) -> sqlx::Result<HashMap<Stage, f64>> {
    let rows: Vec<MedianRow> = sqlx::query_as(concat!(
        "WITH changes AS ( \
           SELECT e.record_id, e.id AS ord, e.created_at AS at, m.stage \
           FROM events e JOIN ",
        entry_table!(),
        " ON m.type = e.type JOIN records r ON r.id = e.record_id \
           WHERE ",
        scope_sql!("$1", "$2"),
        " AND r.updated_at >= $3 \
           UNION ALL \
           SELECT r.id, 0, r.created_at, 'intake' FROM records r \
           WHERE ",
        scope_sql!("$1", "$2"),
        " AND r.updated_at >= $3 \
         ), runs AS ( \
           SELECT *, lead(stage) OVER w AS next_stage FROM changes \
           WINDOW w AS (PARTITION BY record_id ORDER BY ord) \
         ), stays AS ( \
           SELECT stage, at, lead(at) OVER (PARTITION BY record_id ORDER BY ord) AS left_at \
           FROM runs WHERE next_stage IS DISTINCT FROM stage \
         ) \
         SELECT stage, (percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM left_at - at)::float8))::float8 \
           AS median \
         FROM stays WHERE left_at IS NOT NULL AND left_at >= $3 AND stage <> 'done' \
         GROUP BY stage"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(since)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Stage::from_word(&row.stage).map(|stage| (stage, row.median)))
        .collect())
}

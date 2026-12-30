//! The header figures of the board and the Insights page: what shipped and finished lately.

use serde::Serialize;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use super::rows::RowFilter;
use super::sql::{ago_sql, live_sql, scope_sql, terminal_list};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Totals {
    pub shipped_last7_days: i64,
    pub finished_last7_days: i64,
    pub median_seconds_to_accept: Option<f64>,
    pub first_pass_accept_rate: Option<f64>,
    pub exception_rate: Option<f64>,
    pub sent_back_from_verify_last7_days: i64,
    pub sent_back_from_ship_last7_days: i64,
}

#[derive(FromRow)]
struct TotalsRow {
    shipped: i64,
    finished: i64,
    median: Option<f64>,
    first_pass: i64,
    accepted: i64,
    asked: i64,
    ended: i64,
    verify_back: i64,
    ship_back: i64,
}

#[allow(clippy::cast_precision_loss)]
fn ratio(part: i64, whole: i64) -> Option<f64> {
    (whole != 0).then_some(part as f64 / whole as f64)
}

/// The totals of the Workspace (and Product) of the filter, as of its `now`.
pub async fn load_totals(db: impl PgExecutor<'_>, filter: &RowFilter) -> sqlx::Result<Totals> {
    let row: TotalsRow = sqlx::query_as(concat!(
        "WITH tickets AS ( \
           SELECT r.id, r.created_at, NOT ",
        live_sql!(),
        " AS terminal, \
             max(e.created_at) FILTER (WHERE e.type = 'result.accepted') AS accepted_at, \
             max(e.created_at) FILTER (WHERE e.type IN (",
        terminal_list!(),
        ")) AS ended_at, \
             coalesce(bool_or(e.type = 'result.sent-back'), false) AS sent_back, \
             coalesce(bool_or(e.type = 'question.asked'), false) AS asked, \
             count(*) FILTER (WHERE e.type = 'verify.changes' AND e.created_at >= ",
        ago_sql!("$3", "168 hours"),
        ") AS verify_back, \
             count(*) FILTER (WHERE e.type = 'result.sent-back' AND e.created_at >= ",
        ago_sql!("$3", "168 hours"),
        ") AS ship_back \
           FROM records r JOIN events e ON e.record_id = r.id \
           WHERE ",
        scope_sql!("$1", "$2"),
        " AND r.updated_at >= ",
        ago_sql!("$3", "720 hours"),
        " GROUP BY r.id, r.created_at \
         ) \
         SELECT \
           count(*) FILTER (WHERE terminal AND accepted_at IS NOT NULL AND ended_at >= ",
        ago_sql!("$3", "168 hours"),
        ") AS shipped, \
           count(*) FILTER (WHERE terminal AND ended_at >= ",
        ago_sql!("$3", "168 hours"),
        ") AS finished, \
           (percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM accepted_at - created_at)::float8) \
             FILTER (WHERE accepted_at >= ",
        ago_sql!("$3", "720 hours"),
        "))::float8 AS median, \
           count(*) FILTER (WHERE accepted_at >= ",
        ago_sql!("$3", "720 hours"),
        " AND NOT sent_back) AS first_pass, \
           count(*) FILTER (WHERE accepted_at >= ",
        ago_sql!("$3", "720 hours"),
        ") AS accepted, \
           count(*) FILTER (WHERE terminal AND ended_at >= ",
        ago_sql!("$3", "720 hours"),
        " AND asked) AS asked, \
           count(*) FILTER (WHERE terminal AND ended_at >= ",
        ago_sql!("$3", "720 hours"),
        ") AS ended, \
           coalesce(sum(verify_back), 0)::bigint AS verify_back, \
           coalesce(sum(ship_back), 0)::bigint AS ship_back \
         FROM tickets"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(filter.now)
    .fetch_one(db)
    .await?;
    Ok(Totals {
        shipped_last7_days: row.shipped,
        finished_last7_days: row.finished,
        median_seconds_to_accept: row.median,
        first_pass_accept_rate: ratio(row.first_pass, row.accepted),
        exception_rate: ratio(row.asked, row.ended),
        sent_back_from_verify_last7_days: row.verify_back,
        sent_back_from_ship_last7_days: row.ship_back,
    })
}

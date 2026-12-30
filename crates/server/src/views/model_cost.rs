//! The cost of the models of a Workspace over a range of days.

use bauherr_core::views::model_cost::{ModelCostView, ModelDay, ModelTotals, model_cost_view};
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use sqlx::{FromRow, PgConnection};

use super::sql::accepting_list;

#[derive(FromRow)]
struct TotalRow {
    model: String,
    connection: Option<String>,
    connection_name: Option<String>,
    provider: Option<String>,
    runs: i64,
    requests: f64,
    failed: f64,
    cost: Option<f64>,
    unpriced: bool,
    unpriced_requests: f64,
    accepted_tickets: i64,
    accepted_all: i64,
}

#[derive(FromRow)]
struct DayRow {
    model: String,
    connection: Option<String>,
    day: String,
    cost: Option<f64>,
}

macro_rules! scope {
    () => {
        "FROM run_model_cost m JOIN stage_runs s ON s.id = m.run_id JOIN records r ON r.id = s.record_id \
         LEFT JOIN connections c ON c.workspace_id = m.workspace_id AND c.slug = m.connection \
           AND c.kind = 'llm-provider' \
         WHERE r.workspace_id = $1 AND ($2::bigint IS NULL OR r.product_id = $2) AND m.day >= $4"
    };
}

/// The per-model figures of the last `days` days, as of `now`; the Workspace, or one Product of it.
pub async fn model_cost(
    db: &mut PgConnection,
    workspace: i64,
    product: Option<i64>,
    days: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<ModelCostView> {
    let since = now - TimeDelta::days(days);
    let first_day: NaiveDate = since.date_naive();
    let totals: Vec<TotalRow> = sqlx::query_as(concat!(
        "SELECT m.model, m.connection, min(c.name) AS connection_name, min(c.provider) AS provider, \
           count(DISTINCT m.run_id) AS runs, sum(m.requests)::float8 AS requests, \
           sum(m.failed)::float8 AS failed, sum(m.cost_micro_usd)::float8 / 1000000.0 AS cost, \
           bool_or(m.cost_micro_usd IS NULL) AS unpriced, \
           coalesce(sum(m.requests) FILTER (WHERE m.cost_micro_usd IS NULL), 0)::float8 AS unpriced_requests, \
           count(DISTINCT r.id) FILTER (WHERE EXISTS ( \
             SELECT 1 FROM events e WHERE e.record_id = r.id AND e.type IN (",
        accepting_list!(),
        ") AND e.created_at >= $3)) AS accepted_tickets, \
           (SELECT count(DISTINCT e.record_id) FROM events e JOIN records q ON q.id = e.record_id \
             WHERE q.workspace_id = $1 AND ($2::bigint IS NULL OR q.product_id = $2) \
               AND e.type IN (",
        accepting_list!(),
        ") AND e.created_at >= $3) AS accepted_all ",
        scope!(),
        " GROUP BY m.model, m.connection"
    ))
    .bind(workspace)
    .bind(product)
    .bind(since)
    .bind(first_day)
    .fetch_all(&mut *db)
    .await?;
    let daily: Vec<DayRow> = sqlx::query_as(concat!(
        "SELECT m.model, m.connection, to_char(m.day, 'YYYY-MM-DD') AS day, \
           sum(m.cost_micro_usd)::float8 / 1000000.0 AS cost ",
        scope!(),
        " GROUP BY m.model, m.connection, m.day"
    ))
    .bind(workspace)
    .bind(product)
    .bind(since)
    .bind(first_day)
    .fetch_all(db)
    .await?;
    let totals: Vec<ModelTotals> = totals
        .into_iter()
        .map(|row| ModelTotals {
            model: row.model,
            connection: row.connection,
            connection_name: row.connection_name,
            provider: row.provider,
            runs: row.runs,
            requests: row.requests,
            failed: row.failed,
            cost: row.cost,
            unpriced: row.unpriced,
            unpriced_requests: row.unpriced_requests,
            accepted_tickets: row.accepted_tickets,
            accepted_all: row.accepted_all,
        })
        .collect();
    let daily: Vec<ModelDay> = daily
        .into_iter()
        .map(|row| ModelDay {
            model: row.model,
            connection: row.connection,
            day: row.day,
            cost: row.cost,
        })
        .collect();
    Ok(model_cost_view(&totals, &daily, days, now))
}

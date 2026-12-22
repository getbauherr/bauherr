//! The Insights page: where time and money went in the last days.

use bauherr_core::views::cost_view::{CostSummary, summarize_cost};
use bauherr_core::views::insights::{TimeSummary, summarize};
use bauherr_core::views::model_cost::{ModelCostView, outside_since};
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use ts_rs::TS;

use super::model_cost::load_model_cost;
use super::rows::{ProductRef, RowFilter};
use super::sql::scope_sql;
use super::time_load::done_tickets;
use super::totals::{Totals, load_totals};
use crate::gateway::cost_store::outside_cost;
use crate::store::Result;

/// The ranges the page offers, in days.
pub const RANGES: [i64; 3] = [7, 30, 90];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AutoAccepted {
    pub total: i64,
    pub sent_back: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InsightsView {
    #[ts(type = "7 | 30 | 90")]
    pub days: i64,
    pub product: Option<i64>,
    pub products: Vec<ProductRef>,
    pub time: TimeSummary,
    pub cost: CostSummary,
    pub outside: Option<f64>,
    pub models: ModelCostView,
    pub auto_accepted: AutoAccepted,
    pub totals: Totals,
}

#[derive(FromRow)]
struct AutoRow {
    total: i64,
    sent_back: i64,
}

/// The Insights of a Workspace over `days` days. A `product` that is not one of its Products is ignored.
pub async fn insights_page(
    pool: &PgPool,
    workspace: i64,
    product: Option<i64>,
    days: i64,
    now: DateTime<Utc>,
) -> Result<InsightsView> {
    let mut db = pool.acquire().await?;
    let products: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM products WHERE workspace_id = $1 ORDER BY name, id")
            .bind(workspace)
            .fetch_all(&mut *db)
            .await?;
    let product = products
        .iter()
        .map(|(id, _)| *id)
        .find(|id| Some(*id) == product);
    let tickets = done_tickets(&mut db, workspace, product, now, days).await?;
    let since = now - TimeDelta::days(days);
    let outside = outside_cost(pool, workspace)
        .await?
        .map(|stored| stored.days);
    let auto: AutoRow = sqlx::query_as(concat!(
        "SELECT count(*) AS total, count(*) FILTER (WHERE EXISTS ( \
           SELECT 1 FROM events s WHERE s.record_id = e.record_id AND s.type = 'result.sent-back' AND s.id > e.id \
         )) AS sent_back \
         FROM events e JOIN records r ON r.id = e.record_id \
         WHERE ",
        scope_sql!("$1", "$2"),
        " AND e.type = 'result.accepted' AND e.actor = 'factory' AND e.actor_id = 'auto-accept' \
          AND e.created_at >= $3"
    ))
    .bind(workspace)
    .bind(product)
    .bind(since)
    .fetch_one(&mut *db)
    .await?;
    let mut filter = RowFilter::new(workspace, now);
    filter.product = product;
    Ok(InsightsView {
        days,
        product,
        products: products
            .into_iter()
            .map(|(id, name)| ProductRef { id, name })
            .collect(),
        time: summarize(
            &tickets
                .iter()
                .map(|ticket| ticket.time.clone())
                .collect::<Vec<_>>(),
        ),
        cost: summarize_cost(&tickets),
        outside: outside_since(outside.as_ref(), &since.format("%Y-%m-%d").to_string()),
        models: load_model_cost(&mut db, workspace, product, days, now).await?,
        auto_accepted: AutoAccepted {
            total: auto.total,
            sent_back: auto.sent_back,
        },
        totals: load_totals(&mut *db, &filter).await?,
    })
}

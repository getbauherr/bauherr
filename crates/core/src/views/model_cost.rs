//! What each model cost in a range: totals, a daily series and the share of the whole.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use super::fsum;
use super::stages::DAY_MS;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelCostRow {
    pub key: String,
    pub model: String,
    pub provider: String,
    pub connection: Option<String>,
    pub runs: i64,
    pub requests: i64,
    pub failed: i64,
    pub failed_share: Option<f64>,
    pub cost: Option<f64>,
    pub unpriced: bool,
    pub unpriced_requests: i64,
    pub per_accepted: Option<f64>,
    pub series: Vec<f64>,
    pub share: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TopModel {
    pub model: String,
    pub cost: f64,
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelCostView {
    pub rows: Vec<ModelCostRow>,
    pub total: f64,
    pub accepted: i64,
    pub per_accepted: Option<f64>,
    pub requests: i64,
    pub unpriced_requests: i64,
    pub has_unpriced: bool,
    pub failed_share: Option<f64>,
    pub top: Option<TopModel>,
}

/// One model and connection summed over the range, as the database groups it.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelTotals {
    pub model: String,
    pub connection: Option<String>,
    pub connection_name: Option<String>,
    pub provider: Option<String>,
    pub runs: i64,
    pub requests: f64,
    pub failed: f64,
    pub cost: Option<f64>,
    pub unpriced: bool,
    pub unpriced_requests: f64,
    pub accepted_tickets: i64,
    pub accepted_all: i64,
}

/// A model's cost on one day (`YYYY-MM-DD`); a day without a price counts as nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelDay {
    pub model: String,
    pub connection: Option<String>,
    pub day: String,
    pub cost: Option<f64>,
}

fn key_of(model: &str, connection: Option<&str>) -> String {
    format!("{}/{model}", connection.unwrap_or(""))
}

/// The `days + 1` dates ending at `now`'s, oldest first.
pub fn day_keys(now: DateTime<Utc>, days: i64) -> Vec<String> {
    (0..=days)
        .map(|index| {
            let at = now - chrono::TimeDelta::milliseconds((days - index) * DAY_MS);
            at.format("%Y-%m-%d").to_string()
        })
        .collect()
}

/// A JavaScript `Math.round` to a whole count.
#[allow(clippy::cast_possible_truncation)]
fn round(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

#[allow(clippy::cast_precision_loss)]
fn row_of(
    row: &ModelTotals,
    total: f64,
    keys: &[String],
    by_day: Option<&BTreeMap<&str, f64>>,
) -> ModelCostRow {
    ModelCostRow {
        key: key_of(&row.model, row.connection.as_deref()),
        model: row.model.clone(),
        provider: row
            .provider
            .clone()
            .unwrap_or_else(|| "subscription".to_owned()),
        connection: row
            .connection_name
            .clone()
            .or_else(|| row.connection.clone()),
        runs: row.runs,
        requests: round(row.requests),
        failed: round(row.failed),
        failed_share: (row.requests != 0.0).then_some(row.failed / row.requests),
        cost: row.cost,
        unpriced: row.unpriced,
        unpriced_requests: round(row.unpriced_requests),
        per_accepted: row
            .cost
            .filter(|_| row.accepted_tickets != 0)
            .map(|cost| cost / row.accepted_tickets as f64),
        series: keys
            .iter()
            .map(|day| {
                by_day
                    .and_then(|days| days.get(day.as_str()))
                    .copied()
                    .unwrap_or(0.0)
            })
            .collect(),
        share: row
            .cost
            .map(|cost| if total == 0.0 { 0.0 } else { cost / total }),
    }
}

/// The view of the totals and the daily costs of a range of `days` days ending at `now`.
#[allow(clippy::cast_precision_loss)]
pub fn model_cost_view(
    totals: &[ModelTotals],
    daily: &[ModelDay],
    days: i64,
    now: DateTime<Utc>,
) -> ModelCostView {
    let mut series: BTreeMap<String, BTreeMap<&str, f64>> = BTreeMap::new();
    for row in daily {
        series
            .entry(key_of(&row.model, row.connection.as_deref()))
            .or_default()
            .insert(row.day.as_str(), row.cost.unwrap_or(0.0));
    }
    let accepted = totals.first().map_or(0, |row| row.accepted_all);
    let total = fsum(totals.iter().map(|row| row.cost.unwrap_or(0.0)));
    let requests = fsum(totals.iter().map(|row| row.requests));
    let failed = fsum(totals.iter().map(|row| row.failed));
    let unpriced_requests = round(totals.iter().map(|row| row.unpriced_requests).sum());
    let keys = day_keys(now, days);
    let mut rows: Vec<ModelCostRow> = totals
        .iter()
        .map(|row| {
            let key = key_of(&row.model, row.connection.as_deref());
            row_of(row, total, &keys, series.get(&key))
        })
        .collect();
    rows.sort_by(|a, b| {
        b.cost
            .unwrap_or(-1.0)
            .total_cmp(&a.cost.unwrap_or(-1.0))
            .then_with(|| {
                a.key
                    .to_lowercase()
                    .cmp(&b.key.to_lowercase())
                    .then_with(|| b.key.cmp(&a.key))
            })
    });
    let top = rows.first().and_then(|first| {
        first.cost.filter(|cost| *cost != 0.0).map(|cost| TopModel {
            model: first.model.clone(),
            cost,
            share: first.share.unwrap_or(0.0),
        })
    });
    ModelCostView {
        rows,
        total,
        accepted,
        per_accepted: (accepted != 0 && total != 0.0).then_some(total / accepted as f64),
        requests: round(requests),
        unpriced_requests,
        has_unpriced: unpriced_requests > 0,
        failed_share: (requests != 0.0).then_some(failed / requests),
        top,
    }
}

/// The outside cost of the days from `from` (`YYYY-MM-DD`) on, `None` when none was ever stored.
pub fn outside_since(days: Option<&BTreeMap<String, f64>>, from: &str) -> Option<f64> {
    days.map(|days| {
        fsum(
            days.iter()
                .filter(|(day, _)| day.as_str() >= from)
                .map(|(_, cost)| *cost),
        )
    })
}

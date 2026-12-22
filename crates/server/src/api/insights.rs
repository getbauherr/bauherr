//! `GET /api/insights`: the Insights page.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::extract::Bauherr;
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::views::error::store_error;
use crate::views::insights_page::{InsightsView, RANGES, insights_page};

/// The range shown when the query names none of the offered ones.
pub const DEFAULT_RANGE: i64 = 30;

pub fn routes() -> Router<AppState> {
    Router::new().route("/insights", get(insights))
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InsightsPageView {
    pub view: InsightsView,
    pub analytics_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct InsightsQuery {
    days: Option<String>,
    product: Option<String>,
}

fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0.0);
    }
    text.parse::<f64>().ok().filter(|number| number.is_finite())
}

/// The days of the query when it is one of `RANGES`, else the default.
#[allow(clippy::cast_precision_loss)]
fn days_of(text: Option<&str>) -> i64 {
    let asked = text.and_then(number);
    RANGES
        .into_iter()
        .find(|days| asked == Some(*days as f64))
        .unwrap_or(DEFAULT_RANGE)
}

/// The Product of the query when it is a positive whole number.
#[allow(clippy::float_cmp, clippy::cast_precision_loss)]
fn product_of(text: Option<&str>) -> Option<i64> {
    let asked = number(text?)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let id = asked as i64;
    (asked > 0.0 && id as f64 == asked).then_some(id)
}

/// The address of the gateway's analytics, when it is a web address.
pub fn analytics_url(raw: Option<&str>) -> Option<String> {
    let url = reqwest::Url::parse(raw.filter(|raw| !raw.is_empty())?).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

async fn insights(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    query: Result<Query<InsightsQuery>, QueryRejection>,
) -> Result<Json<InsightsPageView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let query = query.map(|Query(query)| query).unwrap_or_default();
    let view = insights_page(
        &state.pool,
        workspace.id,
        product_of(query.product.as_deref()),
        days_of(query.days.as_deref()),
        state.clock.now(),
    )
    .await
    .map_err(store_error)?;
    Ok(Json(InsightsPageView {
        view,
        analytics_url: analytics_url(state.config.gateway.ui_url.as_deref()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_is_one_of_the_offered_or_thirty() {
        let cases = [
            (None, 30),
            (Some("7"), 7),
            (Some("90"), 90),
            (Some(" 7 "), 7),
            (Some("7.0"), 7),
            (Some("8"), 30),
            (Some(""), 30),
            (Some("abc"), 30),
        ];
        for (text, days) in cases {
            assert_eq!(days_of(text), days, "{text:?}");
        }
    }

    #[test]
    fn the_product_is_a_positive_whole_number_or_nothing() {
        let cases = [
            (None, None),
            (Some("5"), Some(5)),
            (Some("0"), None),
            (Some("-2"), None),
            (Some("2.5"), None),
            (Some("x"), None),
            (Some(""), None),
        ];
        for (text, product) in cases {
            assert_eq!(product_of(text), product, "{text:?}");
        }
    }

    #[test]
    fn only_web_addresses_are_offered_as_analytics() {
        let cases = [
            (None, None),
            (Some(""), None),
            (
                Some("https://stats.example.com"),
                Some("https://stats.example.com/"),
            ),
            (
                Some("http://localhost:3000/x"),
                Some("http://localhost:3000/x"),
            ),
            (Some("ftp://stats.example.com"), None),
            (Some("javascript:alert(1)"), None),
            (Some("not a url"), None),
        ];
        for (raw, expected) in cases {
            assert_eq!(analytics_url(raw).as_deref(), expected, "{raw:?}");
        }
    }
}

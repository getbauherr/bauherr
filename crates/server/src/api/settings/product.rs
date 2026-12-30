//! The page of one Product and the first look of its connect wizard.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use ts_rs::TS;

use super::support::id_of;
use crate::alerts::{AlertState, alert_state};
use crate::api::extract::{Access, Bauherr, Role};
use crate::error::{ApiError, Result};
use crate::readiness::{FactsFilter, ReadinessView, readiness};
use crate::settings::guards::{blocked_by_product, record_count_of};
use crate::settings::products::forge_check_names;
use crate::settings::views::Named;
use crate::state::AppState;
use crate::views::first_look::{FirstLook, first_look};
use crate::views::product_settings::{ProductSettings, product_settings};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/products/{id}", get(page))
        .route("/settings/products/{id}/connect", get(connect))
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
struct ProductPageView {
    product: ProductSettings,
    readiness: Option<ReadinessView>,
    connections: Vec<Named>,
    alerts: AlertState,
    forge_checks: Vec<String>,
    /// Only an Admin may delete the Product.
    danger: Option<Danger>,
}

#[derive(Debug, Serialize, TS)]
#[ts(export, rename = "ProductDanger")]
struct Danger {
    tickets: i64,
    blocked: String,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
struct ConnectView {
    product: ProductSettings,
    look: FirstLook,
}

/// The Product of the path when it is one of the current Workspace.
async fn product_of(state: &AppState, access: &Access, id: &str) -> Result<(i64, ProductSettings)> {
    let workspace = access.current.as_ref().ok_or(ApiError::NotFound)?.id;
    let mut conn = state.pool.acquire().await?;
    let product = product_settings(&mut conn, workspace, id_of(id)?)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok((workspace, product))
}

async fn page(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> Result<Json<ProductPageView>> {
    let (workspace, product) = product_of(&state, &access, &id).await?;
    let filter = FactsFilter {
        workspace,
        product: product.id,
        now: state.clock.now(),
    };
    let danger = if access.account.role == Role::Admin {
        Some(Danger {
            tickets: record_count_of(&state.pool, product.id).await?,
            blocked: blocked_by_product(&state.pool, product.id).await?,
        })
    } else {
        None
    };
    let connections = sqlx::query_as(
        "SELECT id, name FROM connections \
         WHERE workspace_id = $1 AND kind IN ('github', 'gitlab') ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(&state.pool)
    .await?;
    let alerts = alert_state(&state.pool, workspace, product.id).await?;
    let forge_checks = forge_check_names(&state.pool, workspace, product.id).await?;
    let mut conn = state.pool.acquire().await?;
    let readiness = readiness(&mut conn, &filter)
        .await
        .map_err(|error| ApiError::Internal(Box::new(error)))?;
    Ok(Json(ProductPageView {
        product,
        readiness,
        connections,
        alerts,
        forge_checks,
        danger,
    }))
}

async fn connect(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> Result<Json<ConnectView>> {
    let (workspace, product) = product_of(&state, &access, &id).await?;
    let mut conn = state.pool.acquire().await?;
    let look = first_look(&mut conn, workspace, product.id, state.clock.now()).await?;
    Ok(Json(ConnectView { product, look }))
}

//! `POST /api/alerts/{product}`: production alerts posted with the Product's secret.

use std::sync::Arc;

use axum::body::to_bytes;
use axum::extract::{Path, Request, State};
use axum::http::header::AUTHORIZATION;
use axum::routing::post;
use axum::{Extension, Router};

use super::requests::writer;
use crate::alerts::{AlertDeps, AlertLimits, AlertReply, MAX_ALERT_BYTES, authorise, handle_alert};
use crate::error::Result;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/alerts/{product}", post(receive))
        .layer(Extension(Arc::new(AlertLimits::default())))
}

async fn receive(
    State(state): State<AppState>,
    Extension(limits): Extension<Arc<AlertLimits>>,
    Path(product): Path<String>,
    request: Request,
) -> Result<AlertReply> {
    let writer = writer(&state);
    let deps = AlertDeps {
        pool: &state.pool,
        writer: &writer,
        keys: &state.keys,
        clock: state.clock.as_ref(),
        limits: &limits,
    };
    let product = product.parse().unwrap_or(0);
    let authorization = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    let Some(target) = authorise(&deps, product, authorization).await? else {
        return Ok(AlertReply::NotFound);
    };
    let body = to_bytes(request.into_body(), MAX_ALERT_BYTES).await.ok();
    Ok(handle_alert(&deps, product, &target, body.as_deref()).await?)
}

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;

use crate::error::Result;
use crate::mirror::hooks::{MAX_BODY_BYTES, receive};
use crate::state::AppState;

/// `POST /hooks/{connection}`, mounted under `/api` without a session: the delivery is checked against the
/// webhook secret of the Connection.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/hooks/{connection}", post(deliver))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

async fn deliver(
    State(state): State<AppState>,
    Path(connection): Path<String>,
    headers: HeaderMap,
    body: std::result::Result<Bytes, BytesRejection>,
) -> Result<StatusCode> {
    let body = match body {
        Ok(body) => body,
        Err(refused) => return Ok(refused.status()),
    };
    let Some(connection) = connection.parse::<i64>().ok().filter(|id| *id >= 1) else {
        return Ok(StatusCode::UNAUTHORIZED);
    };
    let now = state.clock.now();
    Ok(receive(&state.pool, &state.keys, connection, &headers, &body, now).await?)
}

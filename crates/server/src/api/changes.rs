//! `GET /api/changes`: when the tables of the current Workspace last changed. Every refusal answers 401.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use super::extract::Bauherr;
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::store::changes::{ChangesView, changes, requested};

pub fn routes() -> Router<AppState> {
    Router::new().route("/changes", get(read))
}

#[derive(Deserialize)]
struct Asked {
    tables: Option<String>,
}

async fn read(
    State(state): State<AppState>,
    access: Result<Bauherr>,
    Query(asked): Query<Asked>,
) -> Result<Response> {
    let Bauherr(access) = match access {
        Ok(access) => access,
        Err(ApiError::NotFound | ApiError::Unauthorized) => {
            let refusal = Json(json!({ "error": "unauthorized" }));
            return Ok((StatusCode::UNAUTHORIZED, refusal).into_response());
        }
        Err(error) => return Err(error),
    };
    let Some(workspace) = access.current else {
        return Ok(Json(ChangesView::default()).into_response());
    };
    let tables = requested(asked.tables.as_deref())
        .ok_or_else(|| ApiError::Invalid("unknown table".to_owned()))?;
    let view = changes(&state.pool, workspace.id, &tables)
        .await
        .map_err(|error| ApiError::Internal(Box::new(error)))?;
    Ok(Json(view).into_response())
}

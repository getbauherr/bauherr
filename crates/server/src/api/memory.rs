//! `/api/memory`: the Memory documents of the factory, the Workspace and its Products.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};

use super::extract::Bauherr;
use super::requests::typed;
use super::retro::who;
use crate::error::{ApiError, Result};
use crate::retro::actions::ActionResult;
use crate::retro::memory::{
    MemoryQuery, MemoryView, SaveDocumentRequest, memory_view, save_document_action,
};
use crate::state::AppState;

const BAD_INPUT: &str = "Pick a document to save.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/memory", get(page))
        .route("/memory/document", post(save))
}

async fn page(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    query: Result<Query<MemoryQuery>, QueryRejection>,
) -> Result<Json<MemoryView>> {
    let who = who(access)?;
    let query = query.map(|Query(query)| query).unwrap_or_default();
    Ok(Json(memory_view(&state, &who, &query).await?))
}

async fn save(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    body: Result<Json<SaveDocumentRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let who = who(access)?;
    match typed(body, ApiError::Invalid(BAD_INPUT.to_owned())) {
        Ok(request) => Ok(Json(save_document_action(&state, &who, &request).await?)),
        Err(ApiError::Invalid(sentence)) => Ok(Json(ActionResult {
            error: Some(sentence),
        })),
        Err(other) => Err(other),
    }
}

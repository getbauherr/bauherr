//! The routes of the releases page (`port/design/api.md` 2.8).

use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use super::extract::{Access, Bauherr};
use crate::error::{ApiError, Result};
use crate::forge_io::writer::{ForgeWriter, writer_for};
use crate::mirror::OwnWrites;
use crate::releases::{
    self, ActionResult, NoteAddRequest, NoteEditRequest, NoteRef, ProductAt, ReleaseAnswerRequest,
    ReleaseStartRequest, Releaser, ReleasesPageView,
};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/releases", get(page))
        .route("/releases/{product}/notes/write", post(write_notes))
        .route("/releases/{product}/notes/edit", post(edit_note))
        .route("/releases/{product}/notes/add", post(add_note))
        .route("/releases/{product}/notes/remove", post(remove_note))
        .route("/releases/{product}/start", post(start))
        .route("/releases/{product}/answer", post(answer))
}

/// The forge writer a route writes through, as the engine builds its own.
pub(crate) fn forge_writer(state: &AppState) -> ForgeWriter {
    writer_for(
        state.pool.clone(),
        state.forges.clone(),
        state.clock.clone(),
        Arc::new(OwnWrites::new(state.pool.clone())),
    )
}

fn releaser(state: &AppState) -> Releaser {
    Releaser::new(state, forge_writer(state))
}

/// The Product a write names, in the current Workspace; whether it is one of its Products is the releases
/// area's check.
fn product_at(access: &Access, product: &str) -> Result<ProductAt> {
    let workspace = access.current.as_ref().ok_or(ApiError::NotFound)?.id;
    let product = product.parse().ok().filter(|id| *id > 0);
    Ok(ProductAt {
        workspace,
        product: product.ok_or(ApiError::NotFound)?,
    })
}

/// The body of a typed action: one that does not fit is no such action.
fn body<T>(body: std::result::Result<Json<T>, JsonRejection>) -> Result<T> {
    body.map(|Json(body)| body).map_err(|_| ApiError::NotFound)
}

#[derive(Debug, Default, Deserialize)]
struct PageQuery {
    product: Option<String>,
}

async fn page(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    query: std::result::Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<ReleasesPageView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?.id;
    let product = query
        .ok()
        .and_then(|Query(query)| query.product)
        .and_then(|product| product.parse().ok());
    let view = releases::releases_page_view(&releaser(&state), workspace, product).await?;
    Ok(Json(view))
}

async fn write_notes(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(product): Path<String>,
) -> Result<Json<ActionResult>> {
    let at = product_at(&access, &product)?;
    Ok(Json(releases::write_notes(&releaser(&state), at).await?))
}

async fn edit_note(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(product): Path<String>,
    request: std::result::Result<Json<NoteEditRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let at = product_at(&access, &product)?;
    let done = releases::edit_note(&releaser(&state), at, body(request)?).await?;
    Ok(Json(done))
}

async fn add_note(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(product): Path<String>,
    request: std::result::Result<Json<NoteAddRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let at = product_at(&access, &product)?;
    let done = releases::add_note(&releaser(&state), at, body(request)?).await?;
    Ok(Json(done))
}

async fn remove_note(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(product): Path<String>,
    request: std::result::Result<Json<NoteRef>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let at = product_at(&access, &product)?;
    let done = releases::remove_note(&releaser(&state), at, &body(request)?).await?;
    Ok(Json(done))
}

async fn start(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(product): Path<String>,
    request: std::result::Result<Json<ReleaseStartRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let at = product_at(&access, &product)?;
    let request = body(request)?;
    let public_url = state.config.public_url();
    let done = releases::start_release(&releaser(&state), at, &request, public_url).await?;
    Ok(Json(done))
}

async fn answer(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(product): Path<String>,
    request: std::result::Result<Json<ReleaseAnswerRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let at = product_at(&access, &product)?;
    let done = releases::answer_release(&releaser(&state), at, &body(request)?).await?;
    Ok(Json(done))
}

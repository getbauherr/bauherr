//! `/api/retros`: the Retro of a Product, its conversation, its outcome and applying it.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use ts_rs::TS;

use super::extract::{Access, Bauherr};
use super::forms::ActionResult;
use super::requests::typed;
use crate::error::{ApiError, Result};
use crate::retro::Who;
use crate::retro::actions::{
    OutcomeDecideRequest, OutcomeEditRequest, OutcomeResult, ProposalRef, StartRetroRequest,
    StartRetroResult, action, outcome_result, start_retro_action,
};
use crate::retro::apply::apply_retro;
use crate::retro::converse::{accept_proposal, prepare_opening, send_message};
use crate::retro::outcome::{build_outcome, decide_change, decide_ticket, edit_change};
use crate::retro::views::{
    RetroOutcomeView, RetroStartQuery, RetroStartView, RetroView, retro_outcome_view,
    retro_start_view, retro_view,
};
use crate::state::AppState;
use bauherr_core::decisions::Person;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/retros/start", get(start_page))
        .route("/retros", post(start))
        .route("/retros/{id}", get(conversation))
        .route("/retros/{id}/opening", post(opening))
        .route("/retros/{id}/messages", post(message))
        .route("/retros/{id}/accept", post(accept))
        .route("/retros/{id}/outcome", get(outcome_page).post(to_outcome))
        .route("/retros/{id}/outcome/changes/decide", post(change_decide))
        .route("/retros/{id}/outcome/changes/edit", post(change_edit))
        .route("/retros/{id}/outcome/tickets/decide", post(ticket_decide))
        .route("/retros/{id}/apply", post(apply))
}

/// The Bauherr in the current Workspace; 404 without one.
pub(super) fn who(access: Access) -> Result<Who> {
    let workspace = access.current.ok_or(ApiError::NotFound)?.id;
    Ok(Who {
        person: Person {
            id: access.account.id.to_string(),
            role: access.account.role.as_str().to_owned(),
            workspace_ids: vec![workspace],
            name: None,
        },
        workspace,
    })
}

fn retro_id(text: &str) -> Result<i64> {
    text.parse().map_err(|_| ApiError::NotFound)
}

async fn start_page(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    query: Result<Query<RetroStartQuery>, QueryRejection>,
) -> Result<Json<Option<RetroStartView>>> {
    let who = who(access)?;
    let query = query.map(|Query(query)| query).unwrap_or_default();
    Ok(Json(retro_start_view(&state, &who, &query).await?))
}

async fn start(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    body: Result<Json<StartRetroRequest>, JsonRejection>,
) -> Result<Json<StartRetroResult>> {
    let who = who(access)?;
    let request = typed(body, ApiError::NotFound)?;
    Ok(Json(start_retro_action(&state, &who, &request).await?))
}

async fn conversation(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> Result<Json<RetroView>> {
    let who = who(access)?;
    Ok(Json(retro_view(&state, &who, retro_id(&id)?).await?))
}

async fn opening(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> Result<Json<ActionResult>> {
    let who = who(access)?;
    let done = prepare_opening(&state, &who, retro_id(&id)?).await;
    Ok(Json(action(done)?))
}

#[derive(Deserialize, TS)]
#[ts(export)]
struct TextRequest {
    text: String,
}

async fn message(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
    body: Result<Json<TextRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let who = who(access)?;
    let id = retro_id(&id)?;
    let text = typed(body, ApiError::NotFound)?.text;
    Ok(Json(action(send_message(&state, &who, id, &text).await)?))
}

async fn accept(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
    body: Result<Json<ProposalRef>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    let who = who(access)?;
    let id = retro_id(&id)?;
    let proposal = typed(body, ApiError::NotFound)?.id;
    let done = accept_proposal(&state, &who, id, &proposal).await;
    Ok(Json(action(done)?))
}

async fn to_outcome(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> Result<Json<ActionResult>> {
    let who = who(access)?;
    let built = build_outcome(&state.pool, &who, retro_id(&id)?).await;
    Ok(Json(action(built.map(drop))?))
}

async fn outcome_page(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> Result<Json<RetroOutcomeView>> {
    let who = who(access)?;
    Ok(Json(
        retro_outcome_view(&state, &who, retro_id(&id)?).await?,
    ))
}

async fn change_decide(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
    body: Result<Json<OutcomeDecideRequest>, JsonRejection>,
) -> Result<Json<OutcomeResult>> {
    let who = who(access)?;
    let id = retro_id(&id)?;
    let asked = typed(body, ApiError::NotFound)?;
    let done = decide_change(&state.pool, &who, id, &asked.id, asked.value).await;
    Ok(Json(outcome_result(done)?))
}

async fn change_edit(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
    body: Result<Json<OutcomeEditRequest>, JsonRejection>,
) -> Result<Json<OutcomeResult>> {
    let who = who(access)?;
    let id = retro_id(&id)?;
    let asked = typed(body, ApiError::NotFound)?;
    let done = edit_change(&state.pool, &who, id, &asked.id, &asked.add).await;
    Ok(Json(outcome_result(done)?))
}

async fn ticket_decide(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
    body: Result<Json<OutcomeDecideRequest>, JsonRejection>,
) -> Result<Json<OutcomeResult>> {
    let who = who(access)?;
    let id = retro_id(&id)?;
    let asked = typed(body, ApiError::NotFound)?;
    let done = decide_ticket(&state.pool, &who, id, &asked.id, asked.value).await;
    Ok(Json(outcome_result(done)?))
}

async fn apply(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> Result<Json<OutcomeResult>> {
    let who = who(access)?;
    let done = apply_retro(&state, &state.writer, &who, retro_id(&id)?).await;
    Ok(Json(outcome_result(done)?))
}

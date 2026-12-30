//! The Brief answers and the steering chat of a ticket, and its relations to other tickets.

use std::sync::Arc;
use ts_rs::TS;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use bauherr_core::relations::{Edge, RELATION_TYPES, TicketIs, type_of};
use serde::Deserialize;
use serde_json::Value;

use super::actions::TextRequest;
use super::{Acting, acting};
use crate::api::extract::{Access, Bauherr};
use crate::api::forms::{ActionResult, read_body};
use crate::error::{ApiError, Result};
use crate::forge_io::writer::{WriteError, writer_for};
use crate::mirror::OwnWrites;
use crate::refine::{self, Actor, RefineResult};
use crate::requests::is_forge_refusal;
use crate::state::AppState;
use crate::steer::{self, SteerResult};
use crate::views::ticket_relations::{item_of_record, record_of_item};

const NOT_ON_BOARD: &str =
    "That ticket is not on the board, so the link cannot be written to the forge.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tickets/{id}/refine/answer", post(answer))
        .route("/tickets/{id}/refine/pin", post(pin))
        .route("/tickets/{id}/refine/retry", post(retry))
        .route("/tickets/{id}/relations", post(add_relation))
        .route("/tickets/{id}/relations/remove", post(remove_relation))
        .route("/tickets/{id}/steer", post(steer_ticket))
        .route("/tickets/{id}/steer/undone", post(note_undone))
}

type Body = std::result::Result<Json<Value>, JsonRejection>;

#[derive(Clone, Copy)]
enum Turn {
    Answer,
    Pin,
    Retry,
}

async fn refine_turn(
    state: &AppState,
    access: &Access,
    raw: &str,
    body: Body,
    turn: Turn,
) -> Result<Json<RefineResult>> {
    let Acting {
        person,
        workspace,
        id,
    } = acting(state, access, raw).await?;
    let mut input = read_body(body)?.ok_or(ApiError::NotFound)?;
    input
        .as_object_mut()
        .ok_or(ApiError::NotFound)?
        .insert("recordId".to_owned(), id.into());
    let actor = Actor {
        person: &person,
        workspace,
    };
    let engine = &state.engine;
    Ok(Json(match turn {
        Turn::Answer => refine::answer_brief_question(state, engine, &actor, &input).await?,
        Turn::Pin => refine::comment_on_mockup(state, engine, &actor, &input).await?,
        Turn::Retry => refine::retry_refinement(state, engine, &actor, &input).await?,
    }))
}

async fn answer(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: Body,
) -> Result<Json<RefineResult>> {
    refine_turn(&state, &access, &raw, body, Turn::Answer).await
}

async fn pin(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: Body,
) -> Result<Json<RefineResult>> {
    refine_turn(&state, &access, &raw, body, Turn::Pin).await
}

async fn retry(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: Body,
) -> Result<Json<RefineResult>> {
    refine_turn(&state, &access, &raw, body, Turn::Retry).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[ts(export, rename = "RelationGroup")]
#[serde(rename_all = "kebab-case")]
enum Group {
    PartOf,
    BlockedBy,
    Blocks,
    RelatesTo,
}

#[derive(Deserialize, TS)]
#[ts(export)]
struct RelationRequest {
    group: Group,
    other: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Add,
    Remove,
}

fn edge_of(group: Group, mine: i64, other: i64) -> Edge {
    let (from, to, kind) = match group {
        Group::PartOf => (mine, other, "part-of"),
        Group::BlockedBy => (other, mine, "blocks"),
        Group::Blocks => (mine, other, "blocks"),
        Group::RelatesTo => (mine, other, "relates-to"),
    };
    Edge {
        from,
        to,
        kind: kind.to_owned(),
    }
}

/// The end whose issue the forge write is made on; a type the forge does not keep is written as `mine`.
fn keeper_of(edge: &Edge, mine: i64) -> i64 {
    type_of(&edge.kind, &RELATION_TYPES)
        .ok()
        .and_then(|relation| relation.forge)
        .map_or(mine, |forge| match forge.ticket_is {
            TicketIs::To => edge.to,
            TicketIs::From => edge.from,
        })
}

async fn relate(
    state: &AppState,
    access: &Access,
    raw: &str,
    body: std::result::Result<Json<RelationRequest>, JsonRejection>,
    change: Change,
) -> Result<Json<ActionResult>> {
    let Acting { workspace, id, .. } = acting(state, access, raw).await?;
    let given = read_body(body)?
        .filter(|given| given.other > 0)
        .ok_or(ApiError::NotFound)?;
    let mine = item_of_record(&state.pool, workspace, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let edge = edge_of(given.group, mine, given.other);
    let keeper = keeper_of(&edge, mine);
    let keeper_record = if keeper == mine {
        Some(id)
    } else {
        record_of_item(&state.pool, keeper).await?
    };
    let Some(keeper_record) = keeper_record else {
        return Ok(Json(ActionResult::refused(NOT_ON_BOARD)));
    };
    let writer = writer_for(
        state.pool.clone(),
        state.forges.clone(),
        state.clock.clone(),
        Arc::new(OwnWrites::new(state.pool.clone())),
    );
    let written = match change {
        Change::Add => writer.add_relation(keeper_record, edge).await,
        Change::Remove => writer.remove_relation(keeper_record, edge).await,
    };
    match written {
        Ok(()) => Ok(Json(ActionResult::default())),
        Err(error) if !matches!(error, WriteError::Forge(_)) && is_forge_refusal(&error) => {
            Ok(Json(ActionResult::refused(error.to_string())))
        }
        Err(error) => Err(ApiError::Internal(Box::new(error))),
    }
}

async fn add_relation(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<RelationRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    relate(&state, &access, &raw, body, Change::Add).await
}

async fn remove_relation(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<RelationRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    relate(&state, &access, &raw, body, Change::Remove).await
}

async fn steer_ticket(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<TextRequest>, JsonRejection>,
) -> Result<Json<SteerResult>> {
    let Acting {
        person,
        workspace,
        id,
    } = acting(&state, &access, &raw).await?;
    let given = read_body(body)?.ok_or(ApiError::NotFound)?;
    Ok(Json(
        steer::steer_ticket(&state, &person, workspace, id, &given.text).await?,
    ))
}

async fn note_undone(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
) -> Result<StatusCode> {
    let Acting {
        person,
        workspace,
        id,
    } = acting(&state, &access, &raw).await?;
    steer::note_undone(&state, &person, workspace, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

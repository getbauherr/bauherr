//! The ticket and run pages and the actions on a ticket (api.md 2.3). A record or run of another Workspace
//! is an empty 404.

mod actions;
mod talk;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use bauherr_core::decisions::{Person, may_decide};
use bauherr_core::events::Stage;
use bauherr_core::limits::utf16_len;
use bauherr_core::record::diff::{DiffLine, DriftLine, diff_lines, drift_of};
use bauherr_core::views::run_feed::{FeedItem, FeedRunInput, run_feed};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::extract::{Access, Account, Bauherr};
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::views::borrowed::find_steer_conversation;
use crate::views::error::store_error;
use crate::views::messages::{MessageView, messages_of};
use crate::views::run::run_page;
use crate::views::ticket::{TicketView, ticket};
use crate::views::ticket_relations::{
    Candidate, TicketRelations, load_ticket_relations, search_tickets,
};

const QUERY_MAX: usize = 200;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tickets/{id}", get(ticket_page))
        .route("/tickets/{id}/relations/candidates", get(candidates))
        .route("/runs/{id}", get(run_target))
        .merge(actions::routes())
        .merge(talk::routes())
}

/// The built outline against the approved shape: drift lines when the Brief had a shape, else plain diff lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum BuiltShape {
    Drift(Vec<DriftLine>),
    Diff(Vec<DiffLine>),
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketPage {
    pub view: TicketView,
    pub relations: Option<TicketRelations>,
    pub feed: Vec<FeedItem>,
    pub steer: Vec<MessageView>,
    #[ts(
        type = "Array<import(\"../../core/record/diff\").DriftLine> | Array<import(\"../../core/record/diff\").DiffLine> | null"
    )]
    pub built_shape: Option<BuiltShape>,
    pub may: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunTarget {
    pub record_id: i64,
    pub stage: Stage,
}

/// A ticket of the current Workspace and the signed-in Bauherr who acts on it.
struct Acting {
    person: Person,
    workspace: i64,
    id: i64,
}

fn person_of(account: &Account, workspace: i64) -> Person {
    Person {
        id: account.id.to_string(),
        role: account.role.as_str().to_owned(),
        workspace_ids: vec![workspace],
        name: Some(account.email.clone()),
    }
}

async fn acting(state: &AppState, access: &Access, raw: &str) -> Result<Acting> {
    let workspace = access.current.as_ref().ok_or(ApiError::NotFound)?.id;
    let id = id_of(raw)?;
    let known: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM records WHERE id = $1 AND workspace_id = $2")
            .bind(id)
            .bind(workspace)
            .fetch_optional(&state.pool)
            .await?;
    known.ok_or(ApiError::NotFound)?;
    Ok(Acting {
        person: person_of(&access.account, workspace),
        workspace,
        id,
    })
}

#[derive(Deserialize)]
struct CandidateQuery {
    query: String,
}

/// A positive integer id; anything else names nothing.
pub fn id_of(raw: &str) -> Result<i64> {
    raw.parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or(ApiError::NotFound)
}

fn built_shape(view: &TicketView) -> Option<BuiltShape> {
    let outline = view
        .record
        .result
        .as_ref()?
        .outline
        .as_deref()
        .filter(|o| !o.is_empty())?;
    let shape = &view.record.shape;
    Some(if shape.is_empty() {
        BuiltShape::Diff(diff_lines(outline))
    } else {
        BuiltShape::Drift(drift_of(shape, outline))
    })
}

fn feed_of(view: &TicketView) -> Vec<FeedItem> {
    let runs: Vec<FeedRunInput> = view
        .runs
        .iter()
        .map(|run| FeedRunInput {
            id: run.id,
            stage: run.stage,
            role: run.role,
            status: run.status,
            started_at: run.started_at.clone(),
            finished_at: run.finished_at.clone(),
            beat_at: run.beat_at.clone(),
            error: run.error.clone(),
            steps: run.steps.clone(),
        })
        .collect();
    run_feed(&runs, &view.events, &view.steering)
}

async fn ticket_page(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
) -> Result<Json<TicketPage>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let id = id_of(&raw)?;
    let mut conn = state.pool.acquire().await?;
    let view = ticket(&mut conn, workspace.id, id, state.clock.now())
        .await
        .map_err(store_error)?;
    let relations = load_ticket_relations(&mut conn, workspace.id, id)
        .await
        .map_err(store_error)?;
    let steer = match find_steer_conversation(&mut *conn, workspace.id, id).await? {
        Some(conversation) => messages_of(&mut conn, conversation).await?,
        None => Vec::new(),
    };
    let person = person_of(&access.account, workspace.id);
    Ok(Json(TicketPage {
        feed: feed_of(&view),
        built_shape: built_shape(&view),
        may: may_decide(&person, workspace.id),
        view,
        relations,
        steer,
    }))
}

async fn candidates(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    query: std::result::Result<Query<CandidateQuery>, QueryRejection>,
) -> Result<Json<Vec<Candidate>>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let id = id_of(&raw)?;
    let Query(CandidateQuery { query }) = query.map_err(|_| ApiError::NotFound)?;
    if utf16_len(&query) > QUERY_MAX {
        return Err(ApiError::NotFound);
    }
    let mut conn = state.pool.acquire().await?;
    let known: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM records WHERE id = $1 AND workspace_id = $2")
            .bind(id)
            .bind(workspace.id)
            .fetch_optional(&mut *conn)
            .await?;
    if known.is_none() {
        return Err(ApiError::NotFound);
    }
    Ok(Json(
        search_tickets(&mut conn, workspace.id, id, &query).await?,
    ))
}

async fn run_target(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
) -> Result<Json<RunTarget>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let id = id_of(&raw)?;
    let mut conn = state.pool.acquire().await?;
    let page = run_page(&mut conn, workspace.id, id, false, state.clock.now())
        .await
        .map_err(store_error)?;
    Ok(Json(RunTarget {
        record_id: page.ticket.record_id,
        stage: page.stage,
    }))
}

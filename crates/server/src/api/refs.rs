//! `GET /api/refs`: every Ticket of the current Workspace by id and by mention.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};

use super::extract::Bauherr;
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::views::refs::{TicketRefsView, load_ticket_refs};

pub fn routes() -> Router<AppState> {
    Router::new().route("/refs", get(refs))
}

async fn refs(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
) -> Result<Json<TicketRefsView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    Ok(Json(load_ticket_refs(&state.pool, workspace.id).await?))
}

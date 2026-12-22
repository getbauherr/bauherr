//! The factory board and the inbox (api.md rows 8, 9, 11, 12).

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use bauherr_core::events::Stage;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::extract::Bauherr;
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::views::board::{
    BoardCard, BoardScope, ParentScope, RelationKind, lane_cursor, lane_more,
};
use crate::views::factory::{BoardView, FactoryView, LANE_PAGE, load_factory};
use crate::views::inbox::{
    InboxChunk, InboxCursor, InboxGroup, InboxSizes, inbox_more, load_inbox,
};
use crate::views::lanes::LaneCursor;
use crate::views::paging::{PageQuery, next_cursor};
use crate::views::rows::RowFilter;

/// First cards of the inbox group `you`.
const INBOX_PAGE: i64 = 50;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/board", get(board))
        .route("/board/lanes/{stage}", get(lane))
        .route("/inbox", get(inbox))
        .route("/inbox/more", get(more_inbox))
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LaneChunk {
    pub cards: Vec<BoardCard>,
    pub cursor: Option<LaneCursor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxView {
    pub you: InboxChunk,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxMore {
    pub cards: Vec<BoardCard>,
    pub cursor: Option<InboxCursor>,
}

#[derive(Debug, Default, Deserialize)]
struct BoardParams {
    product: Option<String>,
    relation: Option<String>,
    group: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LaneParams {
    product: Option<String>,
    relation: Option<String>,
    parent: Option<String>,
    #[serde(flatten)]
    page: PageQuery,
}

fn positive(text: &str) -> Option<i64> {
    text.parse::<i64>().ok().filter(|number| *number > 0)
}

async fn board(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    params: Result<Query<BoardParams>, QueryRejection>,
) -> Result<Json<FactoryView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let params = params.map(|Query(params)| params).unwrap_or_default();
    let mut filter = RowFilter::new(workspace.id, state.clock.now());
    filter.product = params.product.as_deref().and_then(positive);
    let view = BoardView {
        relation: params.relation.as_deref().and_then(RelationKind::from_word),
        group: params.group.as_deref() == Some("parent"),
    };
    let mut conn = state.pool.acquire().await?;
    Ok(Json(load_factory(&mut conn, &filter, view).await?))
}

async fn lane(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    stage: Result<Path<String>, PathRejection>,
    params: Result<Query<LaneParams>, QueryRejection>,
) -> Result<Json<LaneChunk>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let Path(stage) = stage.map_err(|_| ApiError::NotFound)?;
    let stage = Stage::from_word(&stage)
        .filter(|stage| *stage != Stage::Done)
        .ok_or(ApiError::NotFound)?;
    let Query(params) = params.map_err(|_| ApiError::NotFound)?;
    let mut filter = RowFilter::new(workspace.id, state.clock.now());
    if let Some(product) = &params.product {
        filter.product = Some(positive(product).ok_or(ApiError::NotFound)?);
    }
    let scope = BoardScope {
        relation: params
            .relation
            .as_deref()
            .map(|word| RelationKind::from_word(word).ok_or(ApiError::NotFound))
            .transpose()?,
        parent: params
            .parent
            .as_deref()
            .map(|word| ParentScope::from_word(word).ok_or(ApiError::NotFound))
            .transpose()?,
    };
    let page = params.page.page::<LaneCursor>(LANE_PAGE)?;
    let after = page.cursor.ok_or(ApiError::NotFound)?;
    let mut conn = state.pool.acquire().await?;
    let cards = lane_more(&mut conn, &filter, stage, &after, page.limit, scope).await?;
    Ok(Json(LaneChunk {
        cursor: next_cursor(&cards, page.limit, lane_cursor),
        cards,
    }))
}

async fn inbox(State(state): State<AppState>, Bauherr(access): Bauherr) -> Result<Json<InboxView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let filter = RowFilter::new(workspace.id, state.clock.now());
    let mut conn = state.pool.acquire().await?;
    let first = InboxSizes {
        you: INBOX_PAGE,
        working: 0,
        others: 0,
        done: 0,
    };
    let inbox = load_inbox(&mut conn, &filter, first).await?;
    Ok(Json(InboxView { you: inbox.you }))
}

async fn more_inbox(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    page: PageQuery,
) -> Result<Json<InboxMore>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let page = page.page::<InboxCursor>(INBOX_PAGE)?;
    let after = page.cursor.ok_or(ApiError::NotFound)?;
    let filter = RowFilter::new(workspace.id, state.clock.now());
    let mut conn = state.pool.acquire().await?;
    let chunk = inbox_more(&mut conn, &filter, InboxGroup::You, &after, page.limit).await?;
    let full = usize::try_from(page.limit).is_ok_and(|limit| chunk.cards.len() == limit);
    Ok(Json(InboxMore {
        cursor: chunk.cursor.filter(|_| full),
        cards: chunk.cards,
    }))
}

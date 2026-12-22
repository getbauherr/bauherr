//! The board: Tickets as cards in lanes, with relations, held issues and the relation filters.

use std::collections::HashMap;

use bauherr_core::events::Stage;
use bauherr_core::intake::Action;
use bauherr_core::lifecycle::{CardKind, Role};
use bauherr_core::views::card_meta::{
    BackFrom, DetailInput, Progress, back_from_of, detail_of, progress_of, silent_minutes_of,
};
use bauherr_core::views::iso::iso;
use bauherr_core::views::stages::DAY_MS;
use bauherr_core::views::status::{
    StatusInput, TicketState, TicketStatus, WaitingOn, is_stuck, state_of_card, status_of,
};
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use super::classified::{ClassifyFilter, classified_in};
use super::lanes::{ByStage, LaneCursor, load_lane_after, load_lane_totals, load_lanes};
use super::relations::{CardRelations, load_relations};
use super::rows::{
    Adopted, ClosedAs, Criteria, NoSession, ProductRef, RowFilter, TicketRow, load_rows,
};
use super::sql::{live_sql, scope_sql};
use crate::error::ApiError;

/// The run a card shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CardRun {
    pub role: Role,
    pub leased_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BoardCard {
    pub record_id: i64,
    pub number: i64,
    pub repo: String,
    pub title: String,
    pub product: ProductRef,
    pub stage: Stage,
    pub waiting_on: WaitingOn,
    pub state: TicketState,
    pub status: TicketStatus,
    pub detail: Option<String>,
    pub entered_at: String,
    pub run: Option<CardRun>,
    pub rank: f64,
    #[ts(type = "\"brief\" | \"result\" | \"question\" | null")]
    pub card_kind: Option<CardKind>,
    pub card_reason: Option<String>,
    pub parked_reason: Option<String>,
    pub closed_as: Option<ClosedAs>,
    pub criteria: Option<Criteria>,
    pub adopted: Option<Adopted>,
    pub no_session: Option<NoSession>,
    pub progress: Option<Progress>,
    pub silent_minutes: Option<i64>,
    pub back_from: Option<BackFrom>,
    pub relations: Option<CardRelations>,
}

/// An issue intake holds back: the owner may let it in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HeldItem {
    pub item_id: i64,
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Board {
    pub stages: ByStage<Vec<BoardCard>>,
    pub held: Vec<HeldItem>,
    pub parked: Vec<BoardCard>,
    pub totals: Option<ByStage<i64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    Blocking,
    Blocked,
}

impl RelationKind {
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "blocking" => Some(Self::Blocking),
            "blocked" => Some(Self::Blocked),
            _ => None,
        }
    }

    fn matches(self, relations: &CardRelations) -> bool {
        match self {
            Self::Blocking => !relations.blocks.is_empty(),
            Self::Blocked => !relations.blocked_by.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParentScope {
    With,
    Without,
}

impl ParentScope {
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "with" => Some(Self::With),
            "without" => Some(Self::Without),
            _ => None,
        }
    }
}

/// Which Tickets a board shows by their relations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoardScope {
    pub relation: Option<RelationKind>,
    pub parent: Option<ParentScope>,
}

impl BoardScope {
    fn is_scoped(self) -> bool {
        self.relation.is_some() || self.parent.is_some()
    }
}

fn scoped(
    filter: &RowFilter,
    relations: &HashMap<i64, CardRelations>,
    scope: BoardScope,
) -> RowFilter {
    if !scope.is_scoped() {
        return filter.clone();
    }
    let mut entries: Vec<(&i64, &CardRelations)> = relations.iter().collect();
    entries.sort_by_key(|(id, _)| **id);
    if scope.relation.is_none() && scope.parent == Some(ParentScope::Without) {
        return RowFilter {
            without: entries
                .iter()
                .filter(|(_, related)| related.parent.is_some())
                .map(|(id, _)| **id)
                .collect(),
            ..filter.clone()
        };
    }
    let ids = entries
        .iter()
        .filter(|(_, related)| scope.relation.is_none_or(|kind| kind.matches(related)))
        .filter(|(_, related)| {
            scope
                .parent
                .is_none_or(|parent| related.parent.is_some() == (parent == ParentScope::With))
        })
        .map(|(id, _)| **id)
        .collect();
    RowFilter {
        ids: Some(ids),
        ..filter.clone()
    }
}

/// How many live Tickets block others and how many are blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RelationCounts {
    pub blocking: usize,
    pub blocked: usize,
}

pub async fn relation_counts(
    conn: &mut PgConnection,
    filter: &RowFilter,
) -> sqlx::Result<RelationCounts> {
    let relations = load_relations(&mut *conn, filter.workspace).await?;
    let ids: Vec<i64> = relations.keys().copied().collect();
    let open: Vec<i64> = sqlx::query_scalar(concat!(
        "SELECT r.id FROM records r WHERE ",
        scope_sql!("$1", "$2"),
        " AND ",
        live_sql!(),
        " AND r.id = ANY($3)"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(ids)
    .fetch_all(conn)
    .await?;
    let count = |kind: RelationKind| {
        open.iter()
            .filter(|id| {
                relations
                    .get(id)
                    .is_some_and(|related| kind.matches(related))
            })
            .count()
    };
    Ok(RelationCounts {
        blocking: count(RelationKind::Blocking),
        blocked: count(RelationKind::Blocked),
    })
}

/// A row as a card, without its relations.
pub fn to_card(row: &TicketRow) -> BoardCard {
    let card = row.card.as_ref().map(|stored| &stored.shown);
    let status = status_of(&StatusInput {
        stage: row.stage,
        waiting_on: row.waiting_on,
        card,
        parked: row.parked.as_deref(),
        has_run: row.run.is_some(),
        reviewer: row
            .run
            .as_ref()
            .is_some_and(|run| run.role == Role::Reviewer),
        claimed: row.run.as_ref().is_some_and(|run| run.leased_by.is_some()),
        no_session: row.no_session.is_some(),
        question_drafted: row.question_drafted,
        ended: row.ended,
    });
    let no_session = if status == TicketStatus::WaitingForSession {
        row.no_session_view()
    } else {
        None
    };
    BoardCard {
        record_id: row.record_id,
        number: row.number,
        repo: row.repo.clone(),
        title: row.title.clone(),
        product: ProductRef {
            id: row.product_id,
            name: row.product_name.clone(),
        },
        stage: row.stage,
        waiting_on: row.waiting_on,
        state: state_of_card(
            row.parked.is_some(),
            no_session.is_some(),
            row.waiting_on,
            is_stuck(card),
            row.run.is_some(),
        ),
        status,
        detail: detail_of(&DetailInput {
            card,
            stage: row.stage,
            waiting_on: row.waiting_on,
            run_step: row.run.as_ref().and_then(|run| run.step.as_deref()),
            reporter_round: row.reporter_round,
            verify_rounds: row.verify_rounds,
        }),
        entered_at: iso(&row.entered_at),
        run: row.run.as_ref().map(|run| CardRun {
            role: run.role,
            leased_by: run.leased_by.clone(),
        }),
        rank: row.rank,
        card_kind: card.map(|card| card.card),
        card_reason: card.map(|card| card.reason.clone()),
        parked_reason: row.parked.clone(),
        closed_as: row.closed_as,
        criteria: (row.criteria.total > 0).then_some(row.criteria),
        adopted: row.adopted.clone(),
        no_session,
        progress: progress_of(
            row.run.as_ref().and_then(|run| run.plan_step),
            row.plan_steps,
        ),
        silent_minutes: silent_minutes_of(row.run.as_ref().and_then(|run| run.silent_ms)),
        back_from: back_from_of(&row.moves, row.adopted.is_some(), row.stage),
        relations: None,
    }
}

fn with_relations(row: &TicketRow, relations: &HashMap<i64, CardRelations>) -> BoardCard {
    BoardCard {
        relations: relations.get(&row.record_id).cloned(),
        ..to_card(row)
    }
}

/// The issues intake holds back.
pub async fn held_of(conn: &mut PgConnection, filter: &RowFilter) -> sqlx::Result<Vec<HeldItem>> {
    let found = classified_in(
        conn,
        &ClassifyFilter {
            workspace: filter.workspace,
            product: filter.product,
            now: filter.now,
        },
    )
    .await?;
    Ok(found
        .into_iter()
        .filter(|listed| listed.is(Action::Hold))
        .map(|listed| HeldItem {
            item_id: listed.item_id,
            repo: listed.candidate.repo,
            number: listed.candidate.number,
            title: listed.title,
            url: listed.url,
            author: listed.candidate.item.author,
            reason: listed.selection.reason.to_owned(),
        })
        .collect())
}

fn recently_ended(row: &TicketRow, now: DateTime<Utc>) -> bool {
    row.ended_at
        .is_some_and(|at| at >= now - TimeDelta::milliseconds(7 * DAY_MS))
}

pub fn lane_cursor(card: &BoardCard) -> LaneCursor {
    LaneCursor {
        rank: card.rank,
        entered_at: card.entered_at.clone(),
        id: card.record_id,
    }
}

/// The cards of one lane after `after`.
pub async fn lane_more(
    conn: &mut PgConnection,
    filter: &RowFilter,
    stage: Stage,
    after: &LaneCursor,
    limit: i64,
    scope: BoardScope,
) -> Result<Vec<BoardCard>, ApiError> {
    let relations = load_relations(&mut *conn, filter.workspace).await?;
    let rows = load_lane_after(
        conn,
        &scoped(filter, &relations, scope),
        stage,
        after,
        limit,
    )
    .await?;
    Ok(rows
        .iter()
        .map(|row| with_relations(row, &relations))
        .collect())
}

/// The board of the filter: `limit` cards per lane (all when `None`), parked ones always. Held issues only
/// without a scope, lane totals only with both a scope and a limit.
pub async fn board(
    conn: &mut PgConnection,
    filter: &RowFilter,
    limit: Option<i64>,
    scope: BoardScope,
) -> sqlx::Result<Board> {
    let relations = load_relations(&mut *conn, filter.workspace).await?;
    let only = scoped(filter, &relations, scope);
    let rows = match limit {
        None => load_rows(&mut *conn, &only).await?,
        Some(limit) => load_lanes(&mut *conn, &only, limit).await?,
    };
    let held = if scope.is_scoped() {
        Vec::new()
    } else {
        held_of(&mut *conn, filter).await?
    };
    let totals = match limit {
        Some(_) if scope.is_scoped() => Some(load_lane_totals(&mut *conn, &only).await?),
        _ => None,
    };
    let mut stages = ByStage::<Vec<BoardCard>>::default();
    let mut parked = Vec::new();
    for row in &rows {
        if row.parked.is_some() {
            parked.push(with_relations(row, &relations));
        } else if row.stage != Stage::Done || recently_ended(row, filter.now) {
            stages
                .of_mut(row.stage)
                .push(with_relations(row, &relations));
        }
    }
    Ok(Board {
        stages,
        held,
        parked,
        totals,
    })
}

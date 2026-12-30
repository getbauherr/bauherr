//! The factory page: the board with its stats, holds, capacity and Someday links in one read.

use bauherr_core::views::iso::iso;
use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use super::board::{Board, BoardScope, ParentScope, RelationCounts, board, relation_counts};
use super::capacity::{Capacity, capacity_of};
use super::holds::{Hold, holds};
use super::rows::{ProductRef, RowFilter};
use super::someday::{SOMEDAY, SomedayCount, someday_counts};
use super::stats::{Stats, stage_stats};
use crate::error::ApiError;
use crate::forge_io::connect::web_origin;
use crate::forge_io::limits::active_holds;
use bauherr_forge::ForgeKind;

/// How many cards a lane shows before "more".
pub const LANE_PAGE: i64 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct SomedayLine {
    pub product: i64,
    pub repo: String,
    pub count: i64,
    pub href: String,
}

/// A forge connection that is paused and until when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ForgeHold {
    pub message: String,
    pub until: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FactoryView {
    pub lanes: Board,
    pub parents: Option<Board>,
    pub parked_and_held: Board,
    pub stats: Stats,
    pub held: Vec<Hold>,
    pub someday: Vec<SomedayLine>,
    pub products: Vec<ProductRef>,
    pub relations: RelationCounts,
    pub capacity: Capacity,
    pub forge_holds: Vec<ForgeHold>,
}

/// How the factory page narrows the board by relations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoardView {
    pub relation: Option<super::board::RelationKind>,
    pub group: bool,
}

impl BoardView {
    fn scope(self) -> BoardScope {
        BoardScope {
            relation: self.relation,
            parent: self.group.then_some(ParentScope::Without),
        }
    }
}

fn someday_href(item: &SomedayCount) -> Result<String, ApiError> {
    let base = web_origin(item.forge, &item.config)
        .map_err(|error| ApiError::Internal(Box::new(error)))?;
    Ok(match item.forge {
        ForgeKind::Gitlab => format!("{base}/{}/-/issues?label_name[]={SOMEDAY}", item.repo),
        ForgeKind::Github => format!("{base}/{}/issues?q=is:open+label:{SOMEDAY}", item.repo),
    })
}

async fn products_in(conn: &mut PgConnection, workspace: i64) -> sqlx::Result<Vec<ProductRef>> {
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM products WHERE workspace_id = $1 ORDER BY name, id")
            .bind(workspace)
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| ProductRef { id, name })
        .collect())
}

/// Everything the factory page shows for `filter`, narrowed by `view`.
pub async fn load_factory(
    conn: &mut PgConnection,
    filter: &RowFilter,
    view: BoardView,
) -> Result<FactoryView, ApiError> {
    let scoped = view.relation.is_some() || view.group;
    let lanes = board(conn, filter, Some(LANE_PAGE), view.scope()).await?;
    let parents = if view.group {
        let scope = BoardScope {
            relation: view.relation,
            parent: Some(ParentScope::With),
        };
        Some(board(conn, filter, None, scope).await?)
    } else {
        None
    };
    let parked_and_held = if scoped {
        board(conn, filter, Some(0), BoardScope::default()).await?
    } else {
        lanes.clone()
    };
    let stats = stage_stats(conn, filter).await?;
    let held = holds(conn, filter.workspace, filter.now).await?;
    let mut someday = Vec::new();
    for item in someday_counts(&mut *conn, filter.workspace, filter.product).await? {
        someday.push(SomedayLine {
            href: someday_href(&item)?,
            product: item.product,
            repo: item.repo,
            count: item.count,
        });
    }
    let products = products_in(conn, filter.workspace).await?;
    let relations = relation_counts(conn, filter).await?;
    let capacity = capacity_of(&mut *conn, filter.workspace, filter.now).await?;
    let forge_holds = active_holds(&mut *conn, filter.workspace, filter.now)
        .await?
        .into_iter()
        .map(|hold| ForgeHold {
            message: hold.message,
            until: iso(&hold.until),
        })
        .collect();
    Ok(FactoryView {
        lanes,
        parents,
        parked_and_held,
        stats,
        held,
        someday,
        products,
        relations,
        capacity,
        forge_holds,
    })
}

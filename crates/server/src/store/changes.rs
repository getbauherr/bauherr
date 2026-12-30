//! The stamps behind `GET /api/changes`: when each table of a Workspace last changed. The SPA polls them
//! and reloads what it shows when one moves.

use std::collections::BTreeMap;
use ts_rs::TS;

use serde::Serialize;
use sqlx::{PgExecutor, Postgres, QueryBuilder, Row};

use super::{Result, words};

words! {
    #[derive(ts_rs::TS)]
    #[ts(export)]
    pub enum ChangeTable {
        Records = "records",
        Events = "events",
        StageRuns = "stage_runs",
        MirrorItems = "mirror_items",
        MirrorChecks = "mirror_checks",
        TicketSources = "ticket_sources",
        Connections = "connections",
        AgentSessions = "agent_sessions",
    }
}

impl ChangeTable {
    const fn latest(self) -> &'static str {
        match self {
            Self::Records => "SELECT max(updated_at) FROM records",
            Self::Events => "SELECT max(updated_at) FROM events",
            Self::StageRuns => "SELECT max(updated_at) FROM stage_runs",
            Self::MirrorItems => "SELECT max(updated_at) FROM mirror_items",
            Self::MirrorChecks => "SELECT max(updated_at) FROM mirror_checks",
            Self::TicketSources => {
                "SELECT greatest(max(imported_at), max(facts_at)) FROM ticket_sources"
            }
            Self::Connections => "SELECT max(updated_at) FROM connections",
            Self::AgentSessions => "SELECT max(updated_at) FROM agent_sessions",
        }
    }
}

/// `v` is the newest stamp, 0 when nothing was ever written. A stamp is epoch milliseconds, `None` for a
/// table without rows in the Workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ChangesView {
    pub v: i64,
    pub stamps: BTreeMap<ChangeTable, Option<i64>>,
}

/// The tables a `tables` query names, comma separated; every table when it is absent. `None` when a name
/// is not a table.
pub fn requested(tables: Option<&str>) -> Option<Vec<ChangeTable>> {
    match tables {
        None => Some(ChangeTable::ALL.to_vec()),
        Some(names) => names.split(',').map(ChangeTable::from_word).collect(),
    }
}

pub async fn changes(
    db: impl PgExecutor<'_>,
    workspace: i64,
    tables: &[ChangeTable],
) -> Result<ChangesView> {
    if tables.is_empty() {
        return Ok(ChangesView::default());
    }
    let mut query = QueryBuilder::<Postgres>::new("SELECT ");
    for (at, table) in tables.iter().enumerate() {
        query
            .push(if at == 0 { "" } else { ", " })
            .push("(extract(epoch FROM (")
            .push(table.latest())
            .push(" WHERE workspace_id = ")
            .push_bind(workspace)
            .push(")) * 1000)::bigint");
    }
    let row = query.build().fetch_one(db).await?;
    let mut stamps = BTreeMap::new();
    for (at, table) in tables.iter().enumerate() {
        stamps.insert(*table, row.try_get::<Option<i64>, _>(at)?);
    }
    let v = stamps.values().flatten().copied().max().unwrap_or(0).max(0);
    Ok(ChangesView { v, stamps })
}

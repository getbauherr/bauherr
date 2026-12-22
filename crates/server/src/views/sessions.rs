//! The agent sessions of one person in one Workspace.

use bauherr_core::views::iso::iso;
use bauherr_core::views::stages::IDLE_WINDOW_MS;
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

const LIMIT: i64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SessionState {
    Working,
    Idle,
    Silent,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionTicket {
    pub record_id: i64,
    pub number: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionRow {
    pub id: i64,
    pub role: String,
    pub label: Option<String>,
    pub key_label: String,
    pub connected_at: String,
    pub last_seen_at: String,
    pub state: SessionState,
    pub capacity: i64,
    pub tickets: Vec<SessionTicket>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    role: String,
    label: Option<String>,
    key_label: Option<String>,
    connected_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    closed: bool,
    capacity: i32,
    tickets: Json<Vec<SessionTicket>>,
    seen_recently: bool,
}

/// The newest sessions of `owner` in the Workspace, as of `now`: closed, else working while it holds a
/// claimed run, else idle when seen in the last two minutes, else silent.
pub async fn agent_sessions(
    db: impl PgExecutor<'_>,
    workspace: i64,
    owner: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<SessionRow>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.id, a.role, a.label, k.label AS key_label, \
           coalesce(a.connected_at, a.created_at) AS connected_at, \
           coalesce(a.last_seen_at, a.created_at) AS last_seen_at, \
           a.disconnected_at IS NOT NULL AS closed, a.capacity, live.tickets, \
           coalesce(a.last_seen_at, a.created_at) >= $4 AS seen_recently \
         FROM agent_sessions a \
         LEFT JOIN agent_keys k ON k.id = a.agent_key_id \
         LEFT JOIN LATERAL ( \
           SELECT coalesce(jsonb_agg(jsonb_build_object('recordId', s.record_id, 'number', r.source_number) \
             ORDER BY s.id), '[]'::jsonb) AS tickets \
           FROM stage_runs s JOIN records r ON r.id = s.record_id \
           WHERE s.workspace_id = a.workspace_id AND s.leased_by = a.public_id AND s.status = 'claimed' \
             AND s.lease_expires_at > $3) live ON true \
         WHERE a.workspace_id = $1 AND a.owner_id = $2 \
         ORDER BY coalesce(a.connected_at, a.created_at) DESC, a.id DESC LIMIT $5",
    )
    .bind(workspace)
    .bind(owner)
    .bind(now)
    .bind(now - TimeDelta::milliseconds(IDLE_WINDOW_MS))
    .bind(LIMIT)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let Json(tickets) = row.tickets;
            let state = if row.closed {
                SessionState::Closed
            } else if !tickets.is_empty() {
                SessionState::Working
            } else if row.seen_recently {
                SessionState::Idle
            } else {
                SessionState::Silent
            };
            SessionRow {
                id: row.id,
                role: row.role,
                label: row.label,
                key_label: row.key_label.unwrap_or_default(),
                connected_at: iso(&row.connected_at),
                last_seen_at: iso(&row.last_seen_at),
                state,
                capacity: i64::from(row.capacity),
                tickets,
            }
        })
        .collect())
}

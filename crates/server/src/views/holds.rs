//! What holds up work, for the strip above the board.

use bauherr_core::events::Stage;
use bauherr_core::views::iso::iso;
use bauherr_core::views::status::is_stuck;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use super::not_started::{NotStartedFilter, load_not_started};
use super::rows::{RowFilter, load_rows};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StageQueued {
    pub stage: Stage,
    pub queued: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StuckTicket {
    pub record_id: i64,
    pub repo: String,
    pub number: i64,
}

/// Something that keeps Tickets from moving.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Hold {
    ProductObserving {
        product: i64,
        name: String,
        waiting: i64,
    },
    NoAgentConnected {
        role: String,
        queued: i64,
        by_stage: Vec<StageQueued>,
    },
    RunnerIdle {
        queued: i64,
    },
    TicketsStuck {
        tickets: Vec<StuckTicket>,
    },
    SyncFailed {
        repo: String,
        error: String,
        at: Option<String>,
    },
    ChecksNotStarted {
        record_id: i64,
        number: i64,
        waited_minutes: i64,
    },
}

#[derive(FromRow)]
struct ObservingRow {
    id: i64,
    name: String,
    waiting: i64,
}

#[derive(FromRow)]
struct QueuedRow {
    stage: String,
    role: String,
    executor: String,
    queued: i64,
    stale: i64,
    silent: bool,
}

#[derive(FromRow)]
struct FailedRow {
    repo: String,
    error: String,
    at: Option<DateTime<Utc>>,
}

async fn observing(conn: &mut PgConnection, workspace: i64) -> sqlx::Result<Vec<Hold>> {
    let rows: Vec<ObservingRow> = sqlx::query_as(
        "SELECT p.id, p.name, count(r.id) AS waiting FROM products p \
         JOIN records r ON r.product_id = p.id AND r.workspace_id = p.workspace_id \
           AND (r.waiting_on <> 'nobody' OR r.parked IS NOT NULL) \
         WHERE p.workspace_id = $1 AND p.state = 'observing' \
         GROUP BY p.id, p.name ORDER BY p.id",
    )
    .bind(workspace)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Hold::ProductObserving {
            product: row.id,
            name: row.name,
            waiting: row.waiting,
        })
        .collect())
}

async fn queued_rows(
    conn: &mut PgConnection,
    workspace: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<QueuedRow>> {
    sqlx::query_as(
        "SELECT s.stage, s.role, coalesce(p.executor, 'session') AS executor, count(*) AS queued, \
           count(*) FILTER (WHERE s.created_at < $2) AS stale, \
           NOT EXISTS ( \
             SELECT 1 FROM agent_sessions a WHERE a.workspace_id = s.workspace_id AND a.role = s.role \
               AND a.disconnected_at IS NULL AND a.last_seen_at >= $2) AS silent \
         FROM stage_runs s JOIN records r ON r.id = s.record_id JOIN products p ON p.id = r.product_id \
         WHERE s.workspace_id = $1 AND s.status = 'queued' \
         GROUP BY s.stage, s.role, s.workspace_id, 3 ORDER BY s.role, s.stage",
    )
    .bind(workspace)
    .bind(now - TimeDelta::minutes(10))
    .fetch_all(conn)
    .await
}

fn session_holds(rows: &[QueuedRow]) -> sqlx::Result<Vec<Hold>> {
    let silent: Vec<&QueuedRow> = rows
        .iter()
        .filter(|row| row.executor == "session" && row.silent)
        .collect();
    let mut roles: Vec<&str> = Vec::new();
    for row in &silent {
        if !roles.contains(&row.role.as_str()) {
            roles.push(&row.role);
        }
    }
    roles
        .into_iter()
        .map(|role| {
            let by_stage = silent
                .iter()
                .filter(|row| row.role == role)
                .map(|row| {
                    Stage::from_word(&row.stage)
                        .map(|stage| StageQueued {
                            stage,
                            queued: row.queued,
                        })
                        .ok_or_else(|| {
                            sqlx::Error::Decode(format!("unknown stage {:?}", row.stage).into())
                        })
                })
                .collect::<sqlx::Result<Vec<_>>>()?;
            Ok(Hold::NoAgentConnected {
                role: role.to_owned(),
                queued: by_stage.iter().map(|row| row.queued).sum(),
                by_stage,
            })
        })
        .collect()
}

fn runner_holds(rows: &[QueuedRow]) -> Vec<Hold> {
    let stale: i64 = rows
        .iter()
        .filter(|row| row.executor == "runner")
        .map(|row| row.stale)
        .sum();
    if stale > 0 {
        vec![Hold::RunnerIdle { queued: stale }]
    } else {
        Vec::new()
    }
}

/// The `no-agent-connected` holds only: per role the queued runs no session of that role would take.
pub async fn no_agent_connected(
    conn: &mut PgConnection,
    workspace: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Hold>> {
    session_holds(&queued_rows(conn, workspace, now).await?)
}

async fn stuck(
    conn: &mut PgConnection,
    workspace: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Hold>> {
    let tickets: Vec<StuckTicket> = load_rows(conn, &RowFilter::new(workspace, now))
        .await?
        .into_iter()
        .filter(|row| {
            row.parked.is_none() && is_stuck(row.card.as_ref().map(|stored| &stored.shown))
        })
        .map(|row| StuckTicket {
            record_id: row.record_id,
            repo: row.repo,
            number: row.number,
        })
        .collect();
    Ok(if tickets.is_empty() {
        Vec::new()
    } else {
        vec![Hold::TicketsStuck { tickets }]
    })
}

async fn failed_syncs(conn: &mut PgConnection, workspace: i64) -> sqlx::Result<Vec<Hold>> {
    let rows: Vec<FailedRow> = sqlx::query_as(
        "SELECT repo, last_error AS error, last_polled_at AS at FROM ticket_sources \
         WHERE workspace_id = $1 AND last_error IS NOT NULL ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Hold::SyncFailed {
            repo: row.repo,
            error: row.error,
            at: row.at.as_ref().map(iso),
        })
        .collect())
}

async fn checks_not_started(
    conn: &mut PgConnection,
    workspace: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Hold>> {
    let waiting = load_not_started(
        conn,
        &NotStartedFilter {
            workspace,
            now,
            product: None,
            record: None,
        },
    )
    .await?;
    Ok(waiting
        .into_iter()
        .map(|entry| Hold::ChecksNotStarted {
            record_id: entry.record_id,
            number: entry.number,
            waited_minutes: entry.waited_minutes,
        })
        .collect())
}

/// Every hold: observing Products, queued runs nobody takes, stuck Tickets, failed syncs, checks not started.
pub async fn holds(
    conn: &mut PgConnection,
    workspace: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Hold>> {
    let mut all = observing(conn, workspace).await?;
    let queued = queued_rows(conn, workspace, now).await?;
    all.extend(session_holds(&queued)?);
    all.extend(runner_holds(&queued));
    all.extend(stuck(conn, workspace, now).await?);
    all.extend(failed_syncs(conn, workspace).await?);
    all.extend(checks_not_started(conn, workspace, now).await?);
    Ok(all)
}

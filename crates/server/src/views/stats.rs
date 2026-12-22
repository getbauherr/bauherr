//! Per stage: how many Tickets wait on whom, the median stay, the live runs.

use bauherr_core::events::Stage;
use bauherr_core::views::status::{TicketState, WaitingOn, state_of};
use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use super::rows::RowFilter;
use super::sql::{live_run_sql, scope_sql, stuck_sql};
use super::stays::load_medians;
use super::totals::{Totals, load_totals};
use bauherr_core::lifecycle::Role;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveRunView {
    pub record_id: i64,
    pub number: i64,
    pub role: Role,
    pub leased_by: Option<String>,
    #[ts(type = "\"queued\" | \"claimed\"")]
    pub status: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StateCounts {
    pub owner: i64,
    pub agents: i64,
    pub stuck: i64,
    pub others: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StageStat {
    pub stage: Stage,
    pub counts: StateCounts,
    pub total: i64,
    pub median_seconds: Option<f64>,
    pub runs: Vec<LiveRunView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Stats {
    pub stages: Vec<StageStat>,
    pub totals: Totals,
}

#[derive(FromRow)]
struct CountRow {
    stage: String,
    waiting_on: String,
    stuck: bool,
    has_run: bool,
    n: i64,
}

#[derive(FromRow)]
struct RunRow {
    stage: String,
    record_id: i64,
    number: i64,
    role: String,
    leased_by: Option<String>,
    status: String,
}

fn corrupt(what: &str, word: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("unknown {what} {word:?}").into())
}

/// The stage stats of the filter's Workspace (and Product) as of its `now`.
pub async fn stage_stats(conn: &mut PgConnection, filter: &RowFilter) -> sqlx::Result<Stats> {
    let counts: Vec<CountRow> = sqlx::query_as(concat!(
        "SELECT r.stage, r.waiting_on, ",
        stuck_sql!(),
        " AS stuck, (s.id IS NOT NULL) AS has_run, count(*) AS n \
         FROM records r LEFT JOIN stage_runs s ON ",
        live_run_sql!(),
        " WHERE ",
        scope_sql!("$1", "$2"),
        " AND r.waiting_on <> 'nobody' AND r.parked IS NULL GROUP BY 1, 2, 3, 4"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .fetch_all(&mut *conn)
    .await?;
    let runs: Vec<RunRow> = sqlx::query_as(concat!(
        "SELECT r.stage, s.record_id, r.source_number::bigint AS number, s.role, s.leased_by, s.status \
         FROM stage_runs s JOIN records r ON r.id = s.record_id \
         WHERE ",
        scope_sql!("$1", "$2"),
        " AND s.status IN ('queued', 'claimed') ORDER BY s.id"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .fetch_all(&mut *conn)
    .await?;
    let medians = load_medians(&mut *conn, filter, filter.now - TimeDelta::hours(720)).await?;
    let totals = load_totals(&mut *conn, filter).await?;
    let mut stages = Vec::with_capacity(Stage::WORDS.len());
    for (_, stage) in Stage::WORDS {
        let mut tally = StateCounts::default();
        for row in counts.iter().filter(|row| row.stage == stage.as_str()) {
            let waiting_on = WaitingOn::from_word(&row.waiting_on)
                .ok_or_else(|| corrupt("waiting_on", &row.waiting_on))?;
            match state_of(waiting_on, row.stuck, row.has_run) {
                TicketState::Owner => tally.owner += row.n,
                TicketState::Agents => tally.agents += row.n,
                TicketState::Stuck => tally.stuck += row.n,
                TicketState::Others => tally.others += row.n,
                TicketState::None => {}
            }
        }
        let mut live = Vec::new();
        for run in runs.iter().filter(|run| run.stage == stage.as_str()) {
            live.push(LiveRunView {
                record_id: run.record_id,
                number: run.number,
                role: Role::from_word(&run.role).ok_or_else(|| corrupt("role", &run.role))?,
                leased_by: run.leased_by.clone(),
                status: run.status.clone(),
            });
        }
        stages.push(StageStat {
            stage: *stage,
            total: if *stage == Stage::Done {
                totals.finished_last7_days
            } else {
                tally.owner + tally.agents + tally.stuck + tally.others
            },
            counts: tally,
            median_seconds: medians.get(stage).copied(),
            runs: live,
        });
    }
    Ok(Stats { stages, totals })
}

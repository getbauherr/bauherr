use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, QueryBuilder};

use super::instance_state::{get_state, set_state};
use super::usage::{GatewayRequest, RequestLog, RequestQuery};
use super::{Gateway, GatewayError, iso};
use crate::db;

/// A finished Run is measured once its late log lines had five minutes to arrive.
pub const MEASURE_DELAY: TimeDelta = TimeDelta::minutes(5);
pub const REMEASURE: TimeDelta = TimeDelta::minutes(60);
/// A Run that ended longer ago is not measured again.
pub const MEASURE_WINDOW: TimeDelta = TimeDelta::hours(24);
const BACKFILL_DAYS: i64 = 90;
const OUTSIDE_RECENT_DAYS: i64 = 2;
const RUNNER_LEASE: &str = "runner-%";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunLink {
    /// Requests of an agent session between claim and end.
    Session(String),
    /// A Runner Run; its requests name the run id.
    Run,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostRun {
    pub id: i64,
    pub link: RunLink,
    pub claimed_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
}

/// What the gateway spent on one model for one Run. Counts are fractions when a request was shared
/// between Runs; they are rounded when stored.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelMeasure {
    pub model: String,
    pub connection: Option<String>,
    pub requests: f64,
    pub failed: f64,
    /// USD; `None` when a request had no price: unpriced is never zero.
    pub cost_usd: Option<f64>,
    pub input_tokens: f64,
    pub output_tokens: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub cost_usd: Option<f64>,
    pub input_tokens: f64,
    pub output_tokens: f64,
    pub models: Vec<ModelMeasure>,
}

/// The rules that give gateway requests to Runs (`core::runs`).
pub trait Attribution: Send + Sync {
    /// The measurement of each Run that got at least one request.
    fn attribute(&self, runs: &[CostRun], requests: &[GatewayRequest]) -> HashMap<i64, Measured>;
    /// Priced session requests that fall in no Run, summed in USD by day `YYYY-MM-DD`.
    fn outside_runs(&self, runs: &[CostRun], requests: &[GatewayRequest]) -> BTreeMap<String, f64>;
}

#[derive(Debug, Clone, FromRow)]
struct RunRow {
    id: i64,
    workspace_id: i64,
    slug: String,
    client_session: Option<String>,
    runner: Option<bool>,
    started_at: DateTime<Utc>,
    finished_at: DateTime<Utc>,
}

impl RunRow {
    fn to_run(&self) -> CostRun {
        CostRun {
            id: self.id,
            link: self
                .client_session
                .clone()
                .map_or(RunLink::Run, RunLink::Session),
            claimed_at: self.started_at,
            ended_at: self.finished_at,
        }
    }
}

fn user_of(slug: &str) -> String {
    format!("workspace-{slug}")
}

#[allow(clippy::cast_possible_truncation)]
fn whole(value: f64) -> i64 {
    value.round() as i64
}

fn count(value: f64) -> i32 {
    i32::try_from(whole(value)).unwrap_or(i32::MAX)
}

fn micro_usd(usd: f64) -> i64 {
    whole(usd * 1e6)
}

async fn due_runs(pool: &PgPool, now: DateTime<Utc>) -> Result<Vec<RunRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.id, s.workspace_id, w.slug, s.client_session, (s.leased_by LIKE $1) AS runner,
            s.started_at, s.finished_at
         FROM stage_runs s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.started_at IS NOT NULL AND s.finished_at IS NOT NULL AND s.finished_at <= $2
           AND s.finished_at >= $3
           AND (s.client_session IS NOT NULL OR s.leased_by LIKE $1)
           AND (s.cost_measured_at IS NULL OR s.cost_measured_at <= $4)
         ORDER BY s.id",
    )
    .bind(RUNNER_LEASE)
    .bind(now - MEASURE_DELAY)
    .bind(now - MEASURE_WINDOW)
    .bind(now - REMEASURE)
    .fetch_all(pool)
    .await
}

async fn session_runs(
    pool: &PgPool,
    workspace_id: i64,
    sessions: &[String],
) -> Result<Vec<CostRun>, sqlx::Error> {
    let rows: Vec<RunRow> = sqlx::query_as(
        "SELECT s.id, s.workspace_id, w.slug, s.client_session, false AS runner, s.started_at,
            coalesce(s.finished_at, now()) AS finished_at
         FROM stage_runs s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.workspace_id = $1 AND s.started_at IS NOT NULL AND s.client_session = ANY($2)",
    )
    .bind(workspace_id)
    .bind(sessions)
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(RunRow::to_run).collect())
}

async fn write(
    pool: &PgPool,
    run: &RunRow,
    measured: Option<&Measured>,
    now: DateTime<Utc>,
) -> Result<(), GatewayError> {
    db::transaction(pool, async |conn| {
        let cost = measured.and_then(|m| m.cost_usd).map(micro_usd);
        sqlx::query(
            "UPDATE stage_runs SET cost_measured_at = $1, cost_micro_usd = coalesce($2, cost_micro_usd),
                cost_source = $3, input_tokens = $4, output_tokens = $5, updated_at = now()
             WHERE id = $6",
        )
        .bind(now)
        .bind(cost)
        .bind(cost.map(|_| "gateway"))
        .bind(measured.map(|m| whole(m.input_tokens)))
        .bind(measured.map(|m| whole(m.output_tokens)))
        .bind(run.id)
        .execute(&mut *conn)
        .await?;
        sqlx::query("DELETE FROM run_model_cost WHERE run_id = $1")
            .bind(run.id)
            .execute(&mut *conn)
            .await?;
        let models = measured.map_or(&[][..], |m| m.models.as_slice());
        if models.is_empty() {
            return Ok::<(), GatewayError>(());
        }
        let day: NaiveDate = run.finished_at.date_naive();
        let mut insert = QueryBuilder::new(
            "INSERT INTO run_model_cost (workspace_id, run_id, model, connection, day, requests, failed,
                cost_micro_usd, input_tokens, output_tokens) ",
        );
        insert.push_values(models, |mut row, m| {
            row.push_bind(run.workspace_id)
                .push_bind(run.id)
                .push_bind(&m.model)
                .push_bind(&m.connection)
                .push_bind(day)
                .push_bind(count(m.requests))
                .push_bind(count(m.failed))
                .push_bind(m.cost_usd.map(micro_usd))
                .push_bind(whole(m.input_tokens))
                .push_bind(whole(m.output_tokens));
        });
        insert.build().execute(&mut *conn).await?;
        Ok(())
    })
    .await
}

async fn measure_workspace(
    pool: &PgPool,
    log: &dyn RequestLog,
    attribution: &dyn Attribution,
    due: &[&RunRow],
    now: DateTime<Utc>,
) -> Result<(), GatewayError> {
    let (Some(first), Some(from), Some(to)) = (
        due.first(),
        due.iter().map(|run| run.started_at).min(),
        due.iter().map(|run| run.finished_at).max(),
    ) else {
        return Ok(());
    };
    let mut sessions: Vec<String> = Vec::new();
    for session in due.iter().filter_map(|run| run.client_session.as_ref()) {
        if !sessions.contains(session) {
            sessions.push(session.clone());
        }
    }
    let requests = log
        .requests(&RequestQuery {
            user: user_of(&first.slug),
            sessions: sessions.clone(),
            runs: due
                .iter()
                .filter(|run| run.runner == Some(true))
                .map(|run| run.id.to_string())
                .collect(),
            from,
            to,
        })
        .await?;
    let mut runs = if sessions.is_empty() {
        Vec::new()
    } else {
        session_runs(pool, first.workspace_id, &sessions).await?
    };
    runs.extend(
        due.iter()
            .filter(|run| run.client_session.is_none())
            .map(|run| run.to_run()),
    );
    let measured = attribution.attribute(&runs, &requests);
    for run in due {
        write(pool, run, measured.get(&run.id), now).await?;
    }
    Ok(())
}

/// Measures the finished Runs that are due: gives them their gateway cost, tokens and per-model rows.
/// Returns how many Runs were measured.
pub async fn measure_runs(
    pool: &PgPool,
    log: &dyn RequestLog,
    attribution: &dyn Attribution,
    now: DateTime<Utc>,
) -> Result<usize, GatewayError> {
    let due = due_runs(pool, now).await?;
    let mut workspaces: Vec<i64> = Vec::new();
    for run in &due {
        if !workspaces.contains(&run.workspace_id) {
            workspaces.push(run.workspace_id);
        }
    }
    for workspace in workspaces {
        let of_workspace: Vec<&RunRow> = due
            .iter()
            .filter(|run| run.workspace_id == workspace)
            .collect();
        measure_workspace(pool, log, attribution, &of_workspace, now).await?;
    }
    Ok(due.len())
}

/// What a Workspace's sessions spent outside any Run, by day in USD.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutsideCost {
    pub days: BTreeMap<String, f64>,
    pub measured_at: String,
}

fn outside_key(workspace_id: i64) -> String {
    format!("cost-outside:{workspace_id}")
}

pub async fn outside_cost(
    pool: &PgPool,
    workspace_id: i64,
) -> Result<Option<OutsideCost>, sqlx::Error> {
    get_state(pool, &outside_key(workspace_id)).await
}

async fn sessions_of(pool: &PgPool, workspace_id: i64) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT client_session FROM agent_sessions WHERE workspace_id = $1 AND client_session IS NOT NULL
         UNION SELECT client_session FROM stage_runs WHERE workspace_id = $1 AND client_session IS NOT NULL",
    )
    .bind(workspace_id)
    .fetch_all(pool)
    .await
}

async fn measure_outside(
    pool: &PgPool,
    log: &dyn RequestLog,
    attribution: &dyn Attribution,
    (id, slug): (i64, &str),
    now: DateTime<Utc>,
) -> Result<(), GatewayError> {
    let previous = outside_cost(pool, id).await?;
    let recent = previous
        .as_ref()
        .and_then(|p| DateTime::parse_from_rfc3339(&p.measured_at).ok())
        .is_some_and(|at| now - at.to_utc() < REMEASURE);
    if recent {
        return Ok(());
    }
    let sessions = sessions_of(pool, id).await?;
    let span = TimeDelta::days(if previous.is_some() {
        OUTSIDE_RECENT_DAYS
    } else {
        BACKFILL_DAYS
    });
    let from = (now - span).date_naive().and_time(NaiveTime::MIN).and_utc();
    let (requests, runs) = if sessions.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let query = RequestQuery {
            user: user_of(slug),
            sessions: sessions.clone(),
            runs: Vec::new(),
            from,
            to: now,
        };
        (
            log.requests(&query).await?,
            session_runs(pool, id, &sessions).await?,
        )
    };
    let from_key = from.date_naive().to_string();
    let mut days: BTreeMap<String, f64> = previous
        .map(|p| {
            p.days
                .into_iter()
                .filter(|(day, _)| *day < from_key)
                .collect()
        })
        .unwrap_or_default();
    days.extend(attribution.outside_runs(&runs, &requests));
    set_state(
        pool,
        &outside_key(id),
        &OutsideCost {
            days,
            measured_at: iso(now),
        },
    )
    .await?;
    Ok(())
}

/// Recomputes, at most hourly, the cost of every Workspace that has agent sessions outside Runs.
pub async fn measure_outside_runs(
    pool: &PgPool,
    log: &dyn RequestLog,
    attribution: &dyn Attribution,
    now: DateTime<Utc>,
) -> Result<(), GatewayError> {
    let workspaces: Vec<(i64, String)> = sqlx::query_as(
        "SELECT w.id, w.slug FROM workspaces w WHERE EXISTS (
            SELECT 1 FROM agent_sessions a WHERE a.workspace_id = w.id AND a.client_session IS NOT NULL
         ) ORDER BY w.id",
    )
    .fetch_all(pool)
    .await?;
    for (id, slug) in &workspaces {
        measure_outside(pool, log, attribution, (*id, slug), now).await?;
    }
    Ok(())
}

impl Gateway {
    /// The `measure-cost` job: Runs, then cost outside Runs. Does nothing without the gateway's request log.
    pub async fn measure_cost(
        &self,
        pool: &PgPool,
        attribution: &dyn Attribution,
        now: DateTime<Utc>,
    ) -> Result<usize, GatewayError> {
        if !self.has_request_log() {
            return Ok(0);
        }
        let measured = measure_runs(pool, self, attribution, now).await?;
        measure_outside_runs(pool, self, attribution, now).await?;
        Ok(measured)
    }
}

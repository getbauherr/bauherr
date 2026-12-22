//! `stage_runs`: one row per unit of agent work. Queueing and leases are in `crate::runs::leases`.

use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgExecutor, Row};

use super::{Result, word_of, words};

words! {
    pub enum RunStatus {
        Queued = "queued",
        Claimed = "claimed",
        Submitted = "submitted",
        Failed = "failed",
        Released = "released",
        Expired = "expired",
    }
}

/// A refusal of the run store or of a lease; the sentence tells the agent what to do.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    #[error("{0}")]
    RunNotFound(String),
    #[error("{0}")]
    RunNotClaimed(String),
    #[error("{0}")]
    WrongLeaseToken(String),
    #[error("{0}")]
    RunConflict(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: i64,
    pub record_id: i64,
    pub stage: Stage,
    pub role: Role,
    pub status: RunStatus,
    /// The stage and record version the run was queued for.
    pub fingerprint: String,
    /// 1 once a result was refused: the run has used its one turn to correct it.
    pub attempt: i32,
    pub leased_by: Option<String>,
    pub lease_expires_at: Option<DateTime<Utc>>,
    /// The newest steps the agent reported, oldest first.
    pub steps: Vec<Value>,
    /// `Null` until a result was accepted.
    pub result: Value,
    pub error: Option<String>,
    pub cost_micro_usd: Option<i64>,
    /// The context chosen for the run, frozen at its first read.
    pub context: Option<Value>,
    pub model: Option<String>,
    /// Criterion id to `met` or `open`, as the agent ticks them while it works.
    pub criteria_checks: Map<String, Value>,
}

macro_rules! run_columns {
    () => {
        "id, record_id, stage, role, status, fingerprint, attempt, leased_by, lease_expires_at, steps, result, \
         error, cost_micro_usd, context, model, criteria_checks"
    };
}

pub(crate) use run_columns;

impl FromRow<'_, PgRow> for Run {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        let json = |column: &str| row.try_get::<Option<Value>, _>(column);
        let steps = match row.try_get("steps")? {
            Value::Array(steps) => steps,
            _ => Vec::new(),
        };
        let criteria_checks = match json("criteria_checks")? {
            Some(Value::Object(checks)) => checks,
            _ => Map::new(),
        };
        Ok(Self {
            id: row.try_get("id")?,
            record_id: row.try_get("record_id")?,
            stage: word_of(row, "stage", Stage::from_word)?,
            role: word_of(row, "role", Role::from_word)?,
            status: word_of(row, "status", RunStatus::from_word)?,
            fingerprint: row.try_get("fingerprint")?,
            attempt: row.try_get("attempt")?,
            leased_by: row.try_get("leased_by")?,
            lease_expires_at: row.try_get("lease_expires_at")?,
            steps,
            result: json("result")?.unwrap_or(Value::Null),
            error: row.try_get("error")?,
            cost_micro_usd: row.try_get("cost_micro_usd")?,
            context: json("context")?.filter(|context| !context.is_null()),
            model: row.try_get("model")?,
            criteria_checks,
        })
    }
}

pub(crate) fn not_claimed(id: i64) -> RunError {
    RunError::RunNotClaimed(format!(
        "Run {id} is no longer claimed: it was released or finished."
    ))
}

pub async fn read_run(db: impl PgExecutor<'_>, id: i64) -> Result<Run> {
    let run: Option<Run> = sqlx::query_as(concat!(
        "SELECT ",
        run_columns!(),
        " FROM stage_runs WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?;
    run.ok_or_else(|| {
        RunError::RunNotFound(format!("Run {id} does not exist: check the id.")).into()
    })
}

/// How a claimed run ends when its agent hands in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finish<'a> {
    /// The accepted result.
    Submitted(&'a Value),
    /// Why it failed.
    Failed(&'a str),
}

/// Ends a claimed run as submitted or failed. Whoever calls has checked the lease token.
pub async fn finish_run(
    db: impl PgExecutor<'_>,
    id: i64,
    finish: Finish<'_>,
    now: DateTime<Utc>,
) -> Result<()> {
    let (status, result, error) = match finish {
        Finish::Submitted(result) => (RunStatus::Submitted, result, None),
        Finish::Failed(error) => (RunStatus::Failed, &Value::Null, Some(error)),
    };
    let found: Option<i64> = sqlx::query_scalar(
        "UPDATE stage_runs SET status = $2, result = $3, error = $4, finished_at = $5, updated_at = now()
         WHERE id = $1 AND status = 'claimed' RETURNING id",
    )
    .bind(id)
    .bind(status.as_str())
    .bind(result)
    .bind(error)
    .bind(now)
    .fetch_optional(db)
    .await?;
    found.map(|_| ()).ok_or_else(|| not_claimed(id).into())
}

/// Notes that the run's result was refused once: the next refusal fails it.
pub async fn mark_refused(db: impl PgExecutor<'_>, id: i64) -> Result<()> {
    let found: Option<i64> = sqlx::query_scalar(
        "UPDATE stage_runs SET attempt = 1, updated_at = now() WHERE id = $1 AND status = 'claimed' RETURNING id",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    found.map(|_| ()).ok_or_else(|| not_claimed(id).into())
}

/// Adds what a turn of the Runner cost. A run that is no longer claimed is left alone.
pub async fn add_cost(db: impl PgExecutor<'_>, id: i64, micro_usd: i64) -> Result<()> {
    sqlx::query(
        "UPDATE stage_runs SET cost_micro_usd = coalesce(cost_micro_usd, 0) + $2, updated_at = now()
         WHERE id = $1 AND status = 'claimed'",
    )
    .bind(id)
    .bind(micro_usd)
    .execute(db)
    .await?;
    Ok(())
}

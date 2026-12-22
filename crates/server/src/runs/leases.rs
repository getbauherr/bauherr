//! The queue of runs and the lease an agent holds on one: at most one live run per record, claimed by
//! one agent at a time, kept by heartbeats, and expired when the agent goes silent.

use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordError;
use bauherr_core::runs::steps::{CriteriaChecks, StepInput, StoredStep, step_of};
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgConnection, PgExecutor, Row};

use crate::api::iso;
use crate::auth::{random_token, sha256_hex};
use crate::config::Secret;
use crate::store::runs::{Run, RunError, RunStatus, read_run, run_columns};
use crate::store::{Result, StoreError, word_of, words};

pub const LEASE: TimeDelta = TimeDelta::minutes(30);
pub const EXPIRY_REASON: &str = "no heartbeat for 30 minutes";
pub const MAX_STEPS: i64 = 50;

words! {
    /// Who works the runs of a Product: connected agent sessions, or the Runner of the worker.
    pub enum Executor {
        Session = "session",
        Runner = "runner",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewRun<'a> {
    pub stage: Stage,
    pub role: Role,
    pub fingerprint: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Enqueued {
    Created(Run),
    /// The record already has this run queued or claimed: same stage, same fingerprint.
    Existing(Run),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimInput<'a> {
    pub workspace: i64,
    pub role: Role,
    /// The public id of the agent session, or `runner-<role>`.
    pub by: &'a str,
    pub now: DateTime<Utc>,
    /// Only runs of Products with this executor; `None` takes any.
    pub executor: Option<Executor>,
    pub client_session: Option<&'a str>,
}

/// A claimed run and the token that proves the claim. Only the hash of the token is stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Claimed {
    pub run: Run,
    pub token: Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heartbeat<'a> {
    pub now: DateTime<Utc>,
    /// A step to note; it is stored with `now` as its time.
    pub step: Option<&'a StepInput>,
    /// Laid over the checks already stored.
    pub criteria: Option<&'a CriteriaChecks>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expired {
    pub run_id: i64,
    pub record_id: i64,
    pub stage: Stage,
}

pub fn hash_of(token: &str) -> String {
    sha256_hex(token)
}

/// Queues a run for the record. A record has one live run: asking again for the same stage and
/// fingerprint answers the run that is there, anything else is a `RunConflict`.
pub async fn enqueue(
    conn: &mut PgConnection,
    record_id: i64,
    new: &NewRun<'_>,
) -> Result<Enqueued> {
    let created: Option<Run> = sqlx::query_as(concat!(
        "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, attempt, steps)
         SELECT workspace_id, id, $2, $3, 'queued', $4, 0, '[]'::jsonb FROM records WHERE id = $1
         ON CONFLICT (record_id) WHERE status IN ('queued', 'claimed') DO NOTHING
         RETURNING ",
        run_columns!()
    ))
    .bind(record_id)
    .bind(new.stage.as_str())
    .bind(new.role.as_str())
    .bind(new.fingerprint)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(run) = created {
        return Ok(Enqueued::Created(run));
    }
    let live: Option<Run> = sqlx::query_as(concat!(
        "SELECT ",
        run_columns!(),
        " FROM stage_runs WHERE record_id = $1 AND status IN ('queued', 'claimed')"
    ))
    .bind(record_id)
    .fetch_optional(conn)
    .await?;
    let existing = live.ok_or_else(|| {
        RecordError::RecordNotFound(format!("Record {record_id} does not exist: check the id."))
    })?;
    if existing.stage != new.stage || existing.fingerprint != new.fingerprint {
        return Err(RunError::RunConflict(format!(
            "Record {record_id} has a live run for another stage or version: release it first."
        ))
        .into());
    }
    Ok(Enqueued::Existing(existing))
}

/// Claims the next queued run of the Workspace for the role: lowest rank first, then the oldest. Runs of
/// a Ticket that is done or was closed and not restored are passed over. Two callers never get the same run.
pub async fn claim(db: impl PgExecutor<'_>, input: &ClaimInput<'_>) -> Result<Option<Claimed>> {
    let token = random_token().map_err(|_| StoreError::NoRandom)?;
    let run: Option<Run> = sqlx::query_as(concat!(
        "UPDATE stage_runs SET status = 'claimed', leased_by = $3, lease_token_hash = $4, lease_expires_at = $5,
           started_at = $6, client_session = $7, updated_at = now(),
           model = (SELECT a.model FROM agent_sessions a WHERE a.public_id = $3 AND a.workspace_id = $1)
         WHERE id = (
           SELECT s.id FROM stage_runs s JOIN records r ON r.id = s.record_id
           JOIN products p ON p.id = r.product_id
           WHERE s.status = 'queued' AND s.role = $2 AND s.workspace_id = $1
             AND ($8::text IS NULL OR p.executor = $8)
             AND r.stage <> 'done' AND NOT EXISTS (
               SELECT 1 FROM events e WHERE e.record_id = r.id
                 AND e.type IN ('ticket.closed', 'intake.closed', 'brief.discarded')
                 AND e.id > coalesce((SELECT max(x.id) FROM events x
                   WHERE x.record_id = r.id AND x.type = 'ticket.restored'), 0))
           ORDER BY r.rank, s.created_at, s.id LIMIT 1 FOR UPDATE OF s SKIP LOCKED
         ) AND status = 'queued'
         RETURNING ",
        run_columns!()
    ))
    .bind(input.workspace)
    .bind(input.role.as_str())
    .bind(input.by)
    .bind(hash_of(&token))
    .bind(input.now + LEASE)
    .bind(input.now)
    .bind(input.client_session)
    .bind(input.executor.map(Executor::as_str))
    .fetch_optional(db)
    .await?;
    Ok(run.map(|run| Claimed {
        run,
        token: Secret::new(token),
    }))
}

struct Waiting {
    workspace: i64,
    role: Role,
}

impl FromRow<'_, PgRow> for Waiting {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            workspace: row.try_get("workspace_id")?,
            role: word_of(row, "role", Role::from_word)?,
        })
    }
}

/// Claims the next run for the Runner: among the Workspaces and roles with a queued run of a Runner
/// Product, the one that waits longest goes first.
pub async fn claim_for_runner(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<Option<Claimed>> {
    let waiting: Vec<Waiting> = sqlx::query_as(
        "SELECT s.workspace_id, s.role FROM stage_runs s
         JOIN records r ON r.id = s.record_id JOIN products p ON p.id = r.product_id
         WHERE s.status = 'queued' AND p.executor = 'runner'
         GROUP BY s.workspace_id, s.role ORDER BY min(s.created_at)",
    )
    .fetch_all(&mut *conn)
    .await?;
    for Waiting { workspace, role } in waiting {
        let input = ClaimInput {
            workspace,
            role,
            by: &format!("runner-{role}"),
            now,
            executor: Some(Executor::Runner),
            client_session: None,
        };
        if let Some(claimed) = claim(&mut *conn, &input).await? {
            return Ok(Some(claimed));
        }
    }
    Ok(None)
}

async fn refusal(conn: &mut PgConnection, run_id: i64) -> Result<StoreError> {
    let run = read_run(&mut *conn, run_id).await?;
    if run.status == RunStatus::Claimed {
        return Ok(RunError::WrongLeaseToken(format!(
            "The lease token does not belong to run {run_id}: use the token next_work returned."
        ))
        .into());
    }
    let stage: Option<String> = sqlx::query_scalar("SELECT stage FROM records WHERE id = $1")
        .bind(run.record_id)
        .fetch_optional(conn)
        .await?;
    let sentence = if stage.as_deref() == Some("brief") && run.stage != Stage::Brief {
        format!("Run {run_id} was ended: the ticket went back to Brief. Stop working on it.")
    } else {
        format!(
            "Run {run_id} is {}, not claimed: stop working on it.",
            run.status
        )
    };
    Ok(RunError::RunNotClaimed(sentence).into())
}

async fn held(conn: &mut PgConnection, run_id: i64, run: Option<Run>) -> Result<Run> {
    match run {
        Some(run) => Ok(run),
        None => Err(refusal(conn, run_id).await?),
    }
}

/// The run when `token` holds its lease. A lease past its time still counts until `expire` ends it.
pub async fn authorize(conn: &mut PgConnection, run_id: i64, token: &str) -> Result<Run> {
    let run = sqlx::query_as(concat!(
        "SELECT ",
        run_columns!(),
        " FROM stage_runs WHERE id = $1 AND status = 'claimed' AND lease_token_hash = $2"
    ))
    .bind(run_id)
    .bind(hash_of(token))
    .fetch_optional(&mut *conn)
    .await?;
    held(conn, run_id, run).await
}

/// Extends the lease by `LEASE` from `now`, notes the step and lays the criterion checks over the stored
/// ones. The run keeps its newest `MAX_STEPS` steps.
pub async fn heartbeat(
    conn: &mut PgConnection,
    run_id: i64,
    token: &str,
    beat: Heartbeat<'_>,
) -> Result<Run> {
    let added: Vec<StoredStep> = beat
        .step
        .map(|step| step_of(step.clone(), &iso(beat.now)))
        .into_iter()
        .collect();
    let run = sqlx::query_as(concat!(
        "UPDATE stage_runs SET lease_expires_at = $3, updated_at = now(),
           criteria_checks = coalesce(criteria_checks, '{}'::jsonb) || $4,
           steps = (
             SELECT coalesce(jsonb_agg(t.e ORDER BY t.n), '[]'::jsonb) FROM (
               SELECT e.e, e.n FROM jsonb_array_elements(steps || $5) WITH ORDINALITY AS e(e, n)
               ORDER BY e.n DESC LIMIT $6
             ) t
           )
         WHERE id = $1 AND status = 'claimed' AND lease_token_hash = $2
         RETURNING ",
        run_columns!()
    ))
    .bind(run_id)
    .bind(hash_of(token))
    .bind(beat.now + LEASE)
    .bind(sqlx::types::Json(
        beat.criteria.cloned().unwrap_or_default(),
    ))
    .bind(sqlx::types::Json(added))
    .bind(MAX_STEPS)
    .fetch_optional(&mut *conn)
    .await?;
    held(conn, run_id, run).await
}

/// The agent gives its run back.
pub async fn release(
    conn: &mut PgConnection,
    run_id: i64,
    token: &str,
    now: DateTime<Utc>,
) -> Result<Run> {
    let run = sqlx::query_as(concat!(
        "UPDATE stage_runs SET status = 'released', finished_at = $3, updated_at = now()
         WHERE id = $1 AND status = 'claimed' AND lease_token_hash = $2
         RETURNING ",
        run_columns!()
    ))
    .bind(run_id)
    .bind(hash_of(token))
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    held(conn, run_id, run).await
}

/// Ends every queued or claimed run of the record (of `stage` only, when given) without a token: the
/// Ticket closed, restarted or went back.
pub async fn release_live(
    db: impl PgExecutor<'_>,
    record_id: i64,
    now: DateTime<Utc>,
    stage: Option<Stage>,
) -> Result<Vec<Run>> {
    let runs = sqlx::query_as(concat!(
        "UPDATE stage_runs SET status = 'released', finished_at = $2, updated_at = now()
         WHERE record_id = $1 AND status IN ('queued', 'claimed') AND ($3::text IS NULL OR stage = $3)
         RETURNING ",
        run_columns!()
    ))
    .bind(record_id)
    .bind(now)
    .bind(stage.map(Stage::as_str))
    .fetch_all(db)
    .await?;
    Ok(runs)
}

/// Ends every claimed run whose lease ran out before `now`. The caller logs `run.expired` per run and
/// advances each record.
pub async fn expire(db: impl PgExecutor<'_>, now: DateTime<Utc>) -> Result<Vec<Expired>> {
    let runs: Vec<Run> = sqlx::query_as(concat!(
        "UPDATE stage_runs SET status = 'expired', error = $2, finished_at = $1, updated_at = now()
         WHERE status = 'claimed' AND lease_expires_at < $1
         RETURNING ",
        run_columns!()
    ))
    .bind(now)
    .bind(EXPIRY_REASON)
    .fetch_all(db)
    .await?;
    Ok(runs
        .into_iter()
        .map(|run| Expired {
            run_id: run.id,
            record_id: run.record_id,
            stage: run.stage,
        })
        .collect())
}

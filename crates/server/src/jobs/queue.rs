use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgExecutor};

/// The error of a job that was given up on.
pub const NO_PROGRESS: &str = "reclaimed: no progress";

#[derive(Debug, Clone, PartialEq)]
pub struct NewJob<'a> {
    pub kind: &'a str,
    pub payload: Value,
    /// A queued job with the same key is replaced by this one.
    pub supersede_key: Option<&'a str>,
    pub run_at: DateTime<Utc>,
}

/// A claimed job. `attempts` proves the claim: it changes with every claim.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Job {
    pub id: i64,
    pub kind: String,
    pub payload: Value,
    pub supersede_key: Option<String>,
    pub attempts: i32,
    pub locked_until: DateTime<Utc>,
}

/// Queues a job and returns its id. With a `supersede_key` the latest wins: a job still queued under the key
/// takes over kind, payload and `run_at`; a running one is left alone and a new job is queued next to it.
pub async fn enqueue(db: impl PgExecutor<'_>, job: &NewJob<'_>) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO jobs (kind, payload, supersede_key, run_at) VALUES ($1, $2, $3, $4)
         ON CONFLICT (supersede_key) WHERE status = 'queued' DO UPDATE
         SET kind = excluded.kind, payload = excluded.payload, run_at = excluded.run_at, updated_at = now()
         RETURNING id",
    )
    .bind(job.kind)
    .bind(&job.payload)
    .bind(job.supersede_key)
    .bind(job.run_at)
    .fetch_one(db)
    .await
}

/// Claims the job that is due longest, for `lease`. A running job whose lease ran out is due again, so the
/// work of a dead worker is picked up. Two callers never get the same job.
pub async fn claim(
    db: impl PgExecutor<'_>,
    now: DateTime<Utc>,
    lease: TimeDelta,
) -> Result<Option<Job>, sqlx::Error> {
    sqlx::query_as(
        "UPDATE jobs SET status = 'running', attempts = attempts + 1, locked_until = $2, updated_at = $1
         WHERE id = (
           SELECT id FROM jobs
           WHERE (status = 'queued' AND run_at <= $1) OR (status = 'running' AND locked_until < $1)
           ORDER BY run_at, id
           FOR UPDATE SKIP LOCKED
           LIMIT 1
         )
         RETURNING id, kind, payload, supersede_key, attempts, locked_until",
    )
    .bind(now)
    .bind(now + lease)
    .fetch_optional(db)
    .await
}

/// Removes a finished job. `false` when the claim was lost to another worker.
pub async fn complete(db: impl PgExecutor<'_>, job: &Job) -> Result<bool, sqlx::Error> {
    let done =
        sqlx::query("DELETE FROM jobs WHERE id = $1 AND status = 'running' AND attempts = $2")
            .bind(job.id)
            .bind(job.attempts)
            .execute(db)
            .await?;
    Ok(done.rows_affected() == 1)
}

/// Keeps a job as failed with its error. `false` when the claim was lost to another worker.
pub async fn fail(
    db: impl PgExecutor<'_>,
    job: &Job,
    error: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query(
        "UPDATE jobs SET status = 'failed', locked_until = NULL, last_error = $3, updated_at = $4
         WHERE id = $1 AND status = 'running' AND attempts = $2",
    )
    .bind(job.id)
    .bind(job.attempts)
    .bind(error)
    .bind(now)
    .execute(db)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Fails every running job whose lease ran out for the `max_attempts`th time: a job that takes its worker
/// down, or never ends, is not tried forever. Returns the id and kind of each.
pub async fn give_up(
    db: impl PgExecutor<'_>,
    now: DateTime<Utc>,
    max_attempts: i32,
) -> Result<Vec<(i64, String)>, sqlx::Error> {
    sqlx::query_as(
        "UPDATE jobs SET status = 'failed', locked_until = NULL, last_error = $3, updated_at = $1
         WHERE status = 'running' AND locked_until < $1 AND attempts >= $2
         RETURNING id, kind",
    )
    .bind(now)
    .bind(max_attempts)
    .bind(NO_PROGRESS)
    .fetch_all(db)
    .await
}

/// Deletes the failed jobs that failed before `before`. Returns how many.
pub async fn prune_failed(
    db: impl PgExecutor<'_>,
    before: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    let done = sqlx::query("DELETE FROM jobs WHERE status = 'failed' AND updated_at < $1")
        .bind(before)
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}

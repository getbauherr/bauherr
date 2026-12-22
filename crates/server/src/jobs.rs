use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgExecutor};

/// A task the worker starts by the clock. `cron` has six fields: second, minute, hour, day, month, weekday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub name: &'static str,
    pub cron: &'static str,
}

pub const SCHEDULES: [Schedule; 12] = [
    Schedule::new("reclaim-jobs", "0 * * * * *"),
    Schedule::new("resync-knowledge", "0 * * * * *"),
    Schedule::new("watch-gateway", "0 * * * * *"),
    Schedule::new("refresh-prices", "0 7 * * * *"),
    Schedule::new("purge-workspaces", "0 0 4 * * *"),
    Schedule::new("expire-runs", "0 * * * * *"),
    Schedule::new("sync-mirror", "0 * * * * *"),
    Schedule::new("intake-sweep", "0 * * * * *"),
    Schedule::new("check-readiness", "0 0 8 * * *"),
    Schedule::new("advance-releases", "0 * * * * *"),
    Schedule::new("measure-cost", "0 */5 * * * *"),
    Schedule::new("prune-request-logs", "0 0 3 * * *"),
];

impl Schedule {
    const fn new(name: &'static str, cron: &'static str) -> Self {
        Self { name, cron }
    }

    /// How long after its last sign of life the schedule counts as stale: 26 hours for a daily one, 150 minutes
    /// for an hourly one, three periods for every N minutes, never less than 5 minutes.
    pub fn stale_after(&self) -> TimeDelta {
        let mut fields = self.cron.split_whitespace().skip(1);
        let minute = fields.next().unwrap_or("*");
        let hour = fields.next().unwrap_or("*");
        let number = |field: &str| field.parse::<i64>().ok();
        let floor = TimeDelta::minutes(5);
        if number(hour).is_some() {
            TimeDelta::hours(26)
        } else if number(minute).is_some() {
            TimeDelta::minutes(150)
        } else if let Some(step) = minute.strip_prefix("*/").and_then(number) {
            floor.max(TimeDelta::minutes(step * 3))
        } else {
            floor
        }
    }
}

/// Marks the start of a run of schedule `name`.
pub async fn start_schedule(
    db: impl PgExecutor<'_>,
    name: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO schedules (name, last_started_at) VALUES ($1, $2)
         ON CONFLICT (name) DO UPDATE SET last_started_at = excluded.last_started_at",
    )
    .bind(name)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Marks the end of a run. Only a run without `error` counts as the schedule's last completion.
pub async fn finish_schedule(
    db: impl PgExecutor<'_>,
    name: &str,
    now: DateTime<Utc>,
    error: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE schedules
         SET last_finished_at = CASE WHEN $3::text IS NULL THEN $2 ELSE last_finished_at END, last_error = $3
         WHERE name = $1",
    )
    .bind(name)
    .bind(now)
    .bind(error)
    .execute(db)
    .await?;
    Ok(())
}

/// Names of the schedules whose last completion (or, before the first one, first start) is too long ago.
/// A schedule that never started is not stale: a fresh install is healthy before the worker's first tick.
pub async fn stale_schedules(
    db: impl PgExecutor<'_>,
    now: DateTime<Utc>,
) -> Result<Vec<&'static str>, sqlx::Error> {
    let seen: Vec<(String, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT name, coalesce(last_finished_at, last_started_at) FROM schedules")
            .fetch_all(db)
            .await?;
    Ok(SCHEDULES
        .iter()
        .filter(|schedule| {
            seen.iter().any(|(name, since)| {
                name == schedule.name && since.is_some_and(|at| now - at > schedule.stale_after())
            })
        })
        .map(|schedule| schedule.name)
        .collect())
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allowed_gap_follows_the_schedule() {
        let gap = |cron| Schedule::new("x", cron).stale_after();
        assert_eq!(gap("0 * * * * *"), TimeDelta::minutes(5));
        assert_eq!(gap("0 */5 * * * *"), TimeDelta::minutes(15));
        assert_eq!(gap("0 */1 * * * *"), TimeDelta::minutes(5));
        assert_eq!(gap("0 0 * * * *"), TimeDelta::minutes(150));
        assert_eq!(gap("0 30 3 * * *"), TimeDelta::hours(26));
    }

    #[test]
    fn schedule_names_are_unique() {
        let mut names: Vec<_> = SCHEDULES.iter().map(|schedule| schedule.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SCHEDULES.len());
    }
}

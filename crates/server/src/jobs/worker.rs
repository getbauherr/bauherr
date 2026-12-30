use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use futures_util::future::join_all;
use serde_json::Value;
use sqlx::{Connection, PgConnection};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::handlers::Handlers;
use super::queue::{claim, complete, fail, give_up};
use super::schedule::{SCHEDULES, Schedule, finish_schedule, last_starts, start_schedule};
use crate::state::AppState;

/// The error of a schedule or job nothing is registered for.
pub const NO_HANDLER: &str = "no handler";

const TICK_EVERY: Duration = Duration::from_secs(5);
const HANDLER_TIMEOUT: Duration = Duration::from_hours(1);
const LEASE_MARGIN: TimeDelta = TimeDelta::minutes(1);
const MAX_ATTEMPTS: i32 = 3;
const JOBS_PER_TICK: usize = 10;
const TICK_LOCK_SPACE: i32 = 146;

/// What one tick did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tick {
    /// Another worker held the tick lock: no schedule was looked at.
    pub locked_out: bool,
    /// The schedules that were started, in table order.
    pub schedules: Vec<&'static str>,
    /// How many jobs were claimed.
    pub jobs: usize,
}

/// The loop of `bauherr worker`: starts the schedules that are due and works the job queue.
pub struct Worker {
    state: AppState,
    handlers: Handlers,
    /// How long one handler may run before it is cut off.
    pub handler_timeout: Duration,
    /// The pause between two ticks.
    pub tick_every: Duration,
    stop: CancellationToken,
    lock: Mutex<Option<PgConnection>>,
}

impl Worker {
    #[must_use]
    pub fn new(state: AppState, handlers: Handlers) -> Self {
        Self {
            state,
            handlers,
            handler_timeout: HANDLER_TIMEOUT,
            tick_every: TICK_EVERY,
            stop: CancellationToken::new(),
            lock: Mutex::new(None),
        }
    }

    /// Ends `run` after the handlers that are running; no further one is started.
    pub fn stop(&self) {
        self.stop.cancel();
    }

    /// Ticks until `stop` is called.
    pub async fn run(&self) {
        while !self.stop.is_cancelled() {
            if let Err(error) = self.tick().await {
                tracing::error!(%error, "worker tick failed");
            }
            tokio::select! {
                () = self.stop.cancelled() => {}
                () = tokio::time::sleep(self.tick_every) => {}
            }
        }
    }

    /// One pass. Under the tick lock, which one worker holds at a time, every due schedule is started, all at
    /// once, and the pass waits for them. Meanwhile up to ten due jobs are claimed and run, one after the
    /// other; their lease is their lock.
    pub async fn tick(&self) -> Result<Tick, sqlx::Error> {
        let (schedules, jobs) = tokio::join!(self.run_schedules(), self.run_jobs());
        let schedules = schedules?;
        Ok(Tick {
            locked_out: schedules.is_none(),
            schedules: schedules.unwrap_or_default(),
            jobs: jobs?,
        })
    }

    /// `None` when another worker holds the tick lock. The lock lives on a connection of the worker's own,
    /// outside the pool, so a long pass keeps no pool slot; a connection that failed is opened anew.
    async fn run_schedules(&self) -> Result<Option<Vec<&'static str>>, sqlx::Error> {
        let mut kept = self.lock.lock().await;
        let mut lock = match kept.take() {
            Some(open) => open,
            None => PgConnection::connect_with(&self.state.pool.connect_options()).await?,
        };
        let mine: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1, 0)")
            .bind(TICK_LOCK_SPACE)
            .fetch_one(&mut lock)
            .await?;
        let started = if mine {
            let started = self.run_due().await;
            sqlx::query("SELECT pg_advisory_unlock($1, 0)")
                .bind(TICK_LOCK_SPACE)
                .execute(&mut lock)
                .await?;
            Some(started)
        } else {
            None
        };
        *kept = Some(lock);
        started.transpose()
    }

    async fn run_due(&self) -> Result<Vec<&'static str>, sqlx::Error> {
        let last = last_starts(&self.state.pool).await?;
        let now = self.now();
        let due: Vec<&Schedule> = SCHEDULES
            .iter()
            .filter(|schedule| {
                let since = last.get(schedule.name).copied();
                schedule.is_due(since.unwrap_or(self.state.started_at), now)
            })
            .collect();
        for outcome in join_all(due.iter().map(|schedule| self.run_schedule(schedule))).await {
            outcome?;
        }
        Ok(due.iter().map(|schedule| schedule.name).collect())
    }

    fn now(&self) -> DateTime<Utc> {
        self.state.clock.now()
    }

    async fn run_schedule(&self, schedule: &Schedule) -> Result<(), sqlx::Error> {
        let pool = &self.state.pool;
        start_schedule(pool, schedule.name, self.now()).await?;
        let outcome = self.call(schedule.name, Value::Null).await;
        if let Err(error) = &outcome {
            tracing::error!(schedule = schedule.name, error, "schedule failed");
        }
        finish_schedule(pool, schedule.name, self.now(), outcome.err().as_deref()).await
    }

    async fn run_jobs(&self) -> Result<usize, sqlx::Error> {
        let pool = &self.state.pool;
        let lease =
            TimeDelta::from_std(self.handler_timeout).unwrap_or(TimeDelta::MAX) + LEASE_MARGIN;
        for (job, kind) in give_up(pool, self.now(), MAX_ATTEMPTS).await? {
            tracing::warn!(job, kind, "reclaimed stale job");
        }
        let mut claimed = 0;
        while claimed < JOBS_PER_TICK && !self.stop.is_cancelled() {
            let Some(job) = claim(pool, self.now(), lease).await? else {
                break;
            };
            claimed += 1;
            let mine = match self.call(&job.kind, job.payload.clone()).await {
                Ok(()) => complete(pool, &job).await?,
                Err(error) => {
                    tracing::error!(job = job.id, kind = job.kind, error, "job failed");
                    fail(pool, &job, &error, self.now()).await?
                }
            };
            if !mine {
                tracing::warn!(job = job.id, kind = job.kind, "job lost its claim");
            }
        }
        Ok(claimed)
    }

    async fn call(&self, name: &str, payload: Value) -> Result<(), String> {
        let Some(handler) = self.handlers.get(name) else {
            return Err(NO_HANDLER.to_owned());
        };
        let mut task = tokio::spawn(handler(self.state.clone(), payload));
        match tokio::time::timeout(self.handler_timeout, &mut task).await {
            Ok(Ok(outcome)) => outcome.map_err(|error| error.to_string()),
            Ok(Err(crashed)) => Err(format!("crashed: {crashed}")),
            Err(_) => {
                task.abort();
                Err(format!("timed out after {:?}", self.handler_timeout))
            }
        }
    }
}

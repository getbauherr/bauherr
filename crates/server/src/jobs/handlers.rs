use std::collections::HashMap;
use std::error::Error;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;
use sqlx::PgExecutor;

use super::cost::RunRules;
use super::queue::prune_failed;
use super::schedule::SCHEDULES;
use crate::gateway::prices::Refresh;
use crate::intake::{self, Sweep};
use crate::knowledge::Knowledge;
use crate::mirror::hooks::{MIRROR_ITEM, run_item_job};
use crate::mirror::{LiveNeighbours, sync_sources};
use crate::readiness::{self, refresh_readiness};
use crate::releases::{ReleaseStates, Releaser};
use crate::settings::{Services, archive};
use crate::state::AppState;

/// The kinds of job that are queued on demand.
pub const JOB_KINDS: [&str; 1] = [MIRROR_ITEM];

const FAILED_JOB_RETENTION: TimeDelta = TimeDelta::days(7);
const MAX_WORKSPACES: i64 = 1000;

pub type Outcome = Result<(), Box<dyn Error + Send + Sync>>;

pub(super) type Handler =
    Arc<dyn Fn(AppState, Value) -> Pin<Box<dyn Future<Output = Outcome> + Send>> + Send + Sync>;

/// What the worker runs for a schedule name or a job kind. A schedule gets `Value::Null`, a job its payload.
#[derive(Clone, Default)]
pub struct Handlers(HashMap<&'static str, Handler>);

impl Handlers {
    #[must_use]
    pub fn register<F, Fut>(mut self, name: &'static str, handler: F) -> Self
    where
        F: Fn(AppState, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Outcome> + Send + 'static,
    {
        self.0.insert(
            name,
            Arc::new(move |state, payload| Box::pin(handler(state, payload))),
        );
        self
    }

    /// The handlers this build has code for.
    #[must_use]
    pub fn standard() -> Self {
        Self::default()
            .register("reclaim-jobs", reclaim_jobs)
            .register("resync-knowledge", resync_knowledge)
            .register("watch-gateway", watch_gateway)
            .register("refresh-prices", refresh_prices)
            .register("purge-workspaces", purge_workspaces)
            .register("measure-cost", measure_cost)
            .register("prune-request-logs", prune_request_logs)
            .register("expire-runs", expire_runs)
            .register("sync-mirror", sync_mirror)
            .register("intake-sweep", intake_sweep)
            .register("check-readiness", check_readiness)
            .register("advance-releases", advance_releases)
            .register(MIRROR_ITEM, mirror_item)
    }

    /// The schedule names and job kinds without a handler.
    pub fn open(&self) -> Vec<&'static str> {
        SCHEDULES
            .iter()
            .map(|schedule| schedule.name)
            .chain(JOB_KINDS)
            .filter(|name| !self.0.contains_key(name))
            .collect()
    }

    pub(super) fn get(&self, name: &str) -> Option<&Handler> {
        self.0.get(name)
    }
}

async fn sweep_sessions(db: impl PgExecutor<'_>, now: DateTime<Utc>) -> Result<u64, sqlx::Error> {
    let done = sqlx::query("DELETE FROM sessions WHERE expires_at <= $1")
        .bind(now)
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}

async fn reclaim_jobs(state: AppState, _: Value) -> Outcome {
    let now = state.clock.now();
    prune_failed(&state.pool, now - FAILED_JOB_RETENTION).await?;
    sweep_sessions(&state.pool, now).await?;
    Ok(())
}

async fn resync_knowledge(state: AppState, _: Value) -> Outcome {
    let workspaces: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM workspaces WHERE archived_at IS NULL ORDER BY id LIMIT $1",
    )
    .bind(MAX_WORKSPACES)
    .fetch_all(&state.pool)
    .await?;
    let knowledge = Knowledge {
        pool: &state.pool,
        forges: state.forges.as_ref(),
        clock: state.clock.as_ref(),
    };
    for workspace in workspaces {
        if let Err(error) = knowledge.resync(workspace).await {
            tracing::error!(%error, workspace, "resync-knowledge failed");
        }
    }
    Ok(())
}

async fn watch_gateway(state: AppState, _: Value) -> Outcome {
    if state.config.gateway.url.is_some() {
        state.gateway.check(&state.pool, state.clock.now()).await?;
    }
    Ok(())
}

async fn refresh_prices(state: AppState, _: Value) -> Outcome {
    let refresh = Refresh {
        force: false,
        now: state.clock.now(),
    };
    state.gateway.refresh_prices(&state.pool, refresh).await?;
    Ok(())
}

async fn purge_workspaces(state: AppState, _: Value) -> Outcome {
    let services = Services {
        pool: &state.pool,
        keys: &state.keys,
        gateway: &state.gateway,
        now: state.clock.now(),
    };
    let purged = archive::purge_due(&services).await?;
    if !purged.is_empty() {
        tracing::info!(?purged, "purge-workspaces");
    }
    Ok(())
}

async fn measure_cost(state: AppState, _: Value) -> Outcome {
    let now = state.clock.now();
    state
        .gateway
        .measure_cost(&state.pool, &RunRules, now)
        .await?;
    Ok(())
}

async fn prune_request_logs(state: AppState, _: Value) -> Outcome {
    if state.gateway.has_request_log() {
        state.gateway.prune_request_logs().await?;
    }
    Ok(())
}

async fn expire_runs(state: AppState, _: Value) -> Outcome {
    state.engine.expire_runs().await?;
    Ok(())
}

async fn sync_mirror(state: AppState, _: Value) -> Outcome {
    let neighbours = LiveNeighbours::new(state);
    let result = sync_sources(&neighbours.sync()).await?;
    if result.failed > 0 {
        tracing::warn!(?result, "sync-mirror");
    }
    Ok(())
}

async fn mirror_item(state: AppState, payload: Value) -> Outcome {
    let neighbours = LiveNeighbours::new(state);
    run_item_job(&neighbours.sync(), &payload).await?;
    Ok(())
}

async fn intake_sweep(state: AppState, _: Value) -> Outcome {
    let sweep = Sweep {
        pool: &state.pool,
        engine: &state.engine,
        reactions: &state.engine,
        writer: Some(&state.writer),
    };
    let entered = intake::sweep(&sweep, state.clock.now()).await?;
    if entered > 0 {
        tracing::info!(entered, "intake-sweep");
    }
    Ok(())
}

async fn check_readiness(state: AppState, _: Value) -> Outcome {
    let neighbours = LiveNeighbours::new(state.clone());
    let refresh = readiness::Refresh {
        pool: &state.pool,
        forges: state.forges.as_ref(),
        neighbours: &neighbours,
        release_state: &ReleaseStates(state.pool.clone()),
        clock: state.clock.as_ref(),
    };
    let result = refresh_readiness(&refresh, None).await?;
    if !result.errors.is_empty() {
        tracing::warn!(checked = result.checked, errors = ?result.errors, "check-readiness");
    }
    Ok(())
}

async fn advance_releases(state: AppState, _: Value) -> Outcome {
    let advanced = Releaser::new(&state, state.writer.clone())
        .advance_running()
        .await?;
    if advanced > 0 {
        tracing::info!(advanced, "advance-releases");
    }
    Ok(())
}

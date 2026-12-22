//! The server side of the Runner: `bauherr_runner::Server` over the run queue, the forge and the engine.

mod submit;
mod work;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bauherr_core::runs::errors::RunError as Refusal;
use bauherr_core::runs::steps::{StepInput, step_of};
use bauherr_forge::ForgeError;
use bauherr_runner::pool::Pool;
use bauherr_runner::{
    Beat, Lease, Outcome, Proof, Result, RunnerConfig, RunnerError, Server, Verdict, Work,
};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgConnection;
use sqlx::pool::PoolConnection;

use crate::api::iso;
use crate::engine::{Engine, EngineError};
use crate::forge_io::connect::{ConnectError, Connector};
use crate::forge_io::limits::hold_for_record_error;
use crate::forge_io::writer::{ForgeWriter, MirrorStore, WriteError, writer_for};
use crate::runs::leases::{self, Claimed, Heartbeat, authorize, claim_for_runner};
use crate::state::AppState;
use crate::store::StoreError;
use crate::store::runs::{Run, RunError, add_cost};

/// Time between two looks of the pool at the queue.
pub const POOL_INTERVAL: Duration = Duration::from_secs(5);

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// What the Runner server asks of the run tools and the request comments.
#[async_trait]
pub trait Neighbours: Send + Sync {
    /// The context pack of the run as JSON, with its `skill` and `resultSchema`; no comment counts as
    /// delivered by it.
    async fn pack(&self, run: &Run) -> std::result::Result<Value, BoxError>;
    /// The comments no run has seen yet; they count as delivered to this run afterwards.
    async fn hand_over(&self, run: &Run) -> std::result::Result<Vec<Value>, BoxError>;
}

/// The parts of the process the Runner server works with.
pub struct Parts {
    pub engine: Engine,
    pub mirror: Arc<dyn MirrorStore>,
    pub connector: Arc<Connector>,
    pub neighbours: Arc<dyn Neighbours>,
}

/// `bauherr_runner::Server` over the database, the forge writer and the engine.
pub struct RunnerServer {
    state: AppState,
    engine: Engine,
    writer: ForgeWriter,
    connector: Arc<Connector>,
    neighbours: Arc<dyn Neighbours>,
}

fn lease_error(error: StoreError) -> RunnerError {
    match error {
        StoreError::Run(
            RunError::RunNotClaimed(sentence)
            | RunError::WrongLeaseToken(sentence)
            | RunError::RunNotFound(sentence),
        ) => RunnerError::LeaseLost(sentence),
        other => RunnerError::Server(other.to_string()),
    }
}

fn engine_error(error: EngineError) -> RunnerError {
    match error {
        EngineError::Store(store) => lease_error(store),
        EngineError::Run(Refusal::ModuleMissing(sentence)) => RunnerError::Held(sentence),
        other => RunnerError::Server(other.to_string()),
    }
}

fn server_error(error: impl std::fmt::Display) -> RunnerError {
    RunnerError::Server(error.to_string())
}

impl RunnerServer {
    #[must_use]
    pub fn new(state: &AppState, parts: Parts) -> Self {
        Self {
            state: state.clone(),
            engine: parts.engine,
            writer: writer_for(
                state.pool.clone(),
                state.forges.clone(),
                state.clock.clone(),
                parts.mirror,
            ),
            connector: parts.connector,
            neighbours: parts.neighbours,
        }
    }

    fn now(&self) -> DateTime<Utc> {
        self.state.clock.now()
    }

    async fn conn(&self) -> Result<PoolConnection<sqlx::Postgres>> {
        self.state.pool.acquire().await.map_err(server_error)
    }

    async fn authorized(&self, conn: &mut PgConnection, lease: &Lease) -> Result<Run> {
        authorize(conn, lease.run_id, &lease.token)
            .await
            .map_err(lease_error)
    }

    /// `Held` when the error put the record's Connection on hold: a used-up rate limit or an outage.
    async fn forge_error(&self, record_id: i64, error: &ForgeError) -> RunnerError {
        let held = match self.state.pool.acquire().await {
            Ok(mut conn) => hold_for_record_error(&mut conn, record_id, error, self.now()).await,
            Err(db) => Err(db),
        };
        match held {
            Ok(Some(hold)) => RunnerError::Held(hold.message),
            Ok(None) => server_error(error),
            Err(db) => server_error(db),
        }
    }

    async fn connect_error(&self, record_id: i64, error: ConnectError) -> RunnerError {
        match error {
            ConnectError::Forge(forge) => self.forge_error(record_id, &forge).await,
            other => server_error(other),
        }
    }

    async fn write_error(&self, record_id: i64, error: WriteError) -> RunnerError {
        match error {
            WriteError::Held(hold) => RunnerError::Held(hold.message),
            WriteError::Forge(forge) => self.forge_error(record_id, &forge).await,
            other => server_error(other),
        }
    }

    /// Ends a claimed run that cannot start the way the Runner ends one it cannot finish.
    async fn give_back(&self, lease: &Lease, error: RunnerError) {
        tracing::warn!(run = lease.run_id, %error, "the run did not start");
        let ended = match error {
            RunnerError::LeaseLost(_) => Ok(()),
            RunnerError::Held(_) => self.release(lease).await,
            RunnerError::Server(reason) => self.failed(lease, &reason).await.map(|_| ()),
        };
        if let Err(error) = ended {
            tracing::warn!(run = lease.run_id, %error, "the run that did not start was not ended");
        }
    }
}

#[async_trait]
impl Server for RunnerServer {
    async fn claim(&self) -> Result<Option<Work>> {
        let claimed = {
            let mut conn = self.conn().await?;
            claim_for_runner(&mut conn, self.now()).await
        };
        let Some(Claimed { run, token }) = claimed.map_err(lease_error)? else {
            return Ok(None);
        };
        let lease = Lease {
            run_id: run.id,
            token: token.expose().to_owned(),
        };
        match self.work_of(&run, &lease).await {
            Ok(work) => Ok(Some(work)),
            Err(error) => {
                self.give_back(&lease, error).await;
                Ok(None)
            }
        }
    }

    async fn heartbeat(&self, lease: &Lease, beat: Beat) -> Result<()> {
        let now = self.now();
        let mut conn = self.conn().await?;
        if beat.step.is_none() {
            let run = self.authorized(&mut conn, lease).await?;
            if run.lease_expires_at.is_none_or(|until| until < now) {
                return Err(RunnerError::LeaseLost(format!(
                    "The lease of run {} is gone: nothing was pushed.",
                    run.id
                )));
            }
        }
        let step = beat
            .step
            .map(|text| serde_json::to_value(step_of(StepInput::Text(text), &iso(now))))
            .transpose()
            .map_err(server_error)?;
        let noted = Heartbeat {
            now,
            step: step.as_ref(),
            criteria: None,
        };
        leases::heartbeat(&mut conn, lease.run_id, &lease.token, noted)
            .await
            .map_err(lease_error)?;
        if beat.cost_micro_usd > 0 {
            add_cost(&mut *conn, lease.run_id, beat.cost_micro_usd)
                .await
                .map_err(lease_error)?;
        }
        Ok(())
    }

    async fn git_token(&self, lease: &Lease) -> Result<String> {
        let run = {
            let mut conn = self.conn().await?;
            self.authorized(&mut conn, lease).await?
        };
        let source = self.source_of(run.record_id).await?;
        match self.connector.git_token(&source.connection).await {
            Ok(token) => Ok(token),
            Err(error) => Err(self.connect_error(run.record_id, error).await),
        }
    }

    async fn comments(&self, lease: &Lease) -> Result<Vec<Value>> {
        let run = {
            let mut conn = self.conn().await?;
            self.authorized(&mut conn, lease).await?
        };
        self.neighbours.hand_over(&run).await.map_err(server_error)
    }

    async fn proofs(&self, lease: &Lease, proofs: Vec<Proof>) -> Result<Vec<i64>> {
        self.store_proofs(lease, &proofs).await
    }

    async fn submit(&self, lease: &Lease, outcome: Outcome) -> Result<Verdict> {
        match outcome {
            Outcome::Failed { reason } => self.failed(lease, &reason).await,
            Outcome::Result { result, sealed } => self.result(lease, result, sealed.as_ref()).await,
        }
    }

    async fn release(&self, lease: &Lease) -> Result<()> {
        self.engine
            .release_run(lease.run_id, &lease.token, None)
            .await
            .map_err(engine_error)
    }
}

/// Starts the Runner pool of the worker: `max_runs` runs at once, the queue asked every `POOL_INTERVAL`.
/// The agent is the `claude` on the path; its tool hook is this binary.
pub fn start(state: &AppState, parts: Parts) -> std::io::Result<Pool> {
    let config = RunnerConfig::new(
        PathBuf::from("claude"),
        std::env::current_exe()?,
        state.config.gateway.url.clone(),
    );
    let max = usize::try_from(state.config.max_runs).unwrap_or(1);
    let server = Arc::new(RunnerServer::new(state, parts));
    Ok(bauherr_runner::start_pool(
        server,
        Arc::new(config),
        max,
        POOL_INTERVAL,
    ))
}

//! The lifecycle engine: it advances a Ticket step by step, takes the owner's decisions and the agents'
//! results, and tells the forge what follows.

mod advance;
mod archive;
mod ask;
mod auto_accept;
mod calls;
mod check;
mod config;
mod decide;
mod deferred;
mod effects;
mod for_mirror;
mod gate_facts;
mod merge;
mod outside;
pub mod pack;
mod stop;
mod submit;
mod texts;

use std::sync::Arc;

use async_trait::async_trait;
use bauherr_core::decisions::DecisionError;
use bauherr_core::events::{Actor, AppEvent, Stage};
use bauherr_core::lifecycle::auto_accept::History;
use bauherr_core::runs::errors::RunError;
use bauherr_core::state::Checks;
use chrono::{DateTime, Utc};
use sqlx::pool::PoolConnection;
use sqlx::{PgConnection, PgExecutor, PgPool, Postgres};
use tokio::sync::Semaphore;

pub use self::ask::{AgentQuestion, PARKED_OPTIONS};
pub use self::calls::Engine;
pub use self::config::lifecycle_config;
pub use self::decide::{Decision, drop_criteria};
pub use self::effects::mirror_item;
pub use self::gate_facts::{Check, load_gate_facts};
pub use self::outside::Wired;
pub use self::stop::STOP_TEXT;
pub use self::submit::SubmitResult;
pub use self::texts::CoreTexts;
use crate::clock::Clock;
use crate::db;
use crate::forge_io::writer::ForgeWriter;
use crate::state::Merge;
use crate::store::StoreError;
use crate::store::events::{NewEvent, append_event};
use crate::store::records::StoredRecord;

/// How many steps one `advance` takes at most before it gives up for this call.
pub const MAX_ADVANCE_STEPS: usize = 10;

pub type Result<T, E = EngineError> = std::result::Result<T, E>;

/// A refusal of the engine with the sentence for the person or the agent, or the error behind it.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Decision(#[from] DecisionError),
    /// The agent suggested an action the Ticket cannot take.
    #[error("{0}")]
    SuggestionRefused(String),
    #[error("{0}")]
    NothingToStop(String),
    /// `RecordClosed` or `ModuleMissing`.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The task of a call ended before it answered.
    #[error("{0}")]
    Interrupted(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// What the engine asks of the modules around it. Every answer has a default that changes nothing, so the
/// engine runs before they are wired.
#[async_trait]
pub trait Outside: Send + Sync {
    /// Why no run of `stage` may start for the record now (intake pacing); `None` lets it start.
    async fn start_refusal(
        &self,
        _conn: &mut PgConnection,
        _stored: &StoredRecord,
        _stage: Stage,
    ) -> sqlx::Result<Option<String>> {
        Ok(None)
    }

    /// The parked records to try again once a backlog Brief of the Product of `record_id` was decided.
    async fn parked_near(
        &self,
        _conn: &mut PgConnection,
        _record_id: i64,
    ) -> sqlx::Result<Vec<i64>> {
        Ok(Vec::new())
    }

    /// How the required checks of a commit stand (the Mirror's rule).
    fn checks_state(&self, _checks: &[Check], _required: &[String]) -> Checks {
        Checks::Pending
    }

    /// The screens of the mockups the last accepted Brief run attached, oldest first.
    async fn mockup_screens(
        &self,
        _conn: &mut PgConnection,
        _record_id: i64,
    ) -> sqlx::Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// How many Tickets of the Product were done in the last `days` days, and how many of them were sent back.
    async fn send_back_history(
        &self,
        _conn: &mut PgConnection,
        _workspace: i64,
        _product: i64,
        _now: DateTime<Utc>,
        _days: i64,
    ) -> sqlx::Result<History> {
        Ok(History {
            done: 0,
            sent_back: 0,
        })
    }
}

/// The `Outside` that answers nothing: every run may start, no check has finished, no Ticket was done.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unwired;

impl Outside for Unwired {}

struct Core {
    pool: PgPool,
    clock: Arc<dyn Clock>,
    merge: Arc<dyn Merge>,
    forge: Option<ForgeWriter>,
    outside: Arc<dyn Outside>,
    slots: Semaphore,
}

impl Core {
    fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    async fn conn(&self) -> sqlx::Result<PoolConnection<Postgres>> {
        self.pool.acquire().await
    }

    async fn locked<T, F>(&self, record_id: i64, work: F) -> Result<T>
    where
        F: AsyncFnOnce(&mut PgConnection) -> Result<T>,
    {
        let _slot = self.slots.acquire().await.ok();
        db::with_record_lock(&self.pool, record_id, work).await
    }
}

async fn append(
    db: impl PgExecutor<'_>,
    record_id: i64,
    event: AppEvent,
    actor: Actor,
    actor_id: Option<&str>,
) -> Result<()> {
    let new = NewEvent {
        event,
        actor,
        actor_id: actor_id.map(str::to_owned),
    };
    append_event(db, record_id, &new).await?;
    Ok(())
}

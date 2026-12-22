//! Runs the reactions of a Ticket under its lock and hands what follows to the engine.

use bauherr_core::events::{Actor, AppEvent, EventType, Stage};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{Config, fold_options};
use bauherr_core::state::State;
use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool};
use tokio::sync::SemaphorePermit;

use super::react::react;
use super::react_store::{load_react_input, open_records, records_of_items};
use super::{BoxError, MirrorError};
use crate::db::with_record_lock;
use crate::runs::leases::release_live;
use crate::store::events::{NewEvent, append_event, read_events};
use crate::store::records::read_record;

/// The engine calls a reaction ends in.
#[async_trait::async_trait]
pub trait Engine: Send + Sync {
    /// The lifecycle settings of the product of the Ticket.
    async fn config_for(&self, record_id: i64) -> Result<Config, BoxError>;
    /// Moves the Ticket on after events were appended.
    async fn advance(&self, record_id: i64) -> Result<(), BoxError>;
    /// Rewrites the status comment of the Ticket: the effect `status`.
    async fn write_status(&self, record_id: i64) -> Result<(), BoxError>;
    /// A place among the calls that may hold a record lock, kept until it is dropped. A reaction waits for
    /// it before it takes a pool connection, so it never keeps one from the advance it waits for.
    async fn slot(&self) -> Option<SemaphorePermit<'_>>;
}

fn actor_of(event: &AppEvent) -> Actor {
    if event.kind() == EventType::ReporterReplied {
        Actor::Reporter
    } else {
        Actor::Factory
    }
}

async fn release_stale_verify(
    conn: &mut PgConnection,
    record_id: i64,
    state: &State,
    now: DateTime<Utc>,
) -> Result<(), MirrorError> {
    let live = state.run.as_ref().map(|run| run.run_id.as_str());
    for run in release_live(&mut *conn, record_id, now, Some(Stage::Verify)).await? {
        let run_id = run.id.to_string();
        if live != Some(run_id.as_str()) {
            continue;
        }
        let event = AppEvent::RunReleased {
            stage: run.stage,
            run_id,
        };
        append_event(&mut *conn, record_id, &new_event(event)).await?;
    }
    Ok(())
}

fn new_event(event: AppEvent) -> NewEvent {
    NewEvent {
        actor: actor_of(&event),
        event,
        actor_id: None,
    }
}

fn stales_verify(event: &AppEvent) -> bool {
    matches!(
        event.kind(),
        EventType::PullAdopted | EventType::PullConflicted
    )
}

async fn react_locked(
    pool: &PgPool,
    engine: &dyn Engine,
    record_id: i64,
    config: &Config,
    now: DateTime<Utc>,
) -> Result<Vec<AppEvent>, MirrorError> {
    let _slot = engine.slot().await;
    with_record_lock(pool, record_id, async |conn: &mut PgConnection| {
        let stored = read_record(&mut *conn, record_id).await?;
        let events = read_events(&mut *conn, record_id).await?;
        let state = fold(
            events.iter().map(|stored| &stored.event),
            fold_options(config),
        );
        let closed_for_good = state
            .closed
            .is_some_and(|closed| closed != bauherr_core::events::Closed::Archived);
        if closed_for_good || state.stage == Stage::Done {
            return Ok(Vec::new());
        }
        let input = load_react_input(conn, &stored, &state, &events, config, now).await?;
        let derived = input.as_ref().map(react).unwrap_or_default();
        for event in &derived {
            append_event(&mut *conn, record_id, &new_event(event.clone())).await?;
        }
        if derived.iter().any(stales_verify) {
            release_stale_verify(conn, record_id, &state, now).await?;
        }
        Ok(derived)
    })
    .await
}

/// Lets each Ticket react to the Mirror, one after the other. A Ticket that appended an event is advanced;
/// one whose pull request now conflicts also gets its status comment rewritten.
pub async fn react_to_records(
    pool: &PgPool,
    engine: &dyn Engine,
    now: DateTime<Utc>,
    record_ids: &[i64],
) -> Result<(), MirrorError> {
    for &record_id in record_ids {
        let config = engine
            .config_for(record_id)
            .await
            .map_err(MirrorError::Outside)?;
        let appended = react_locked(pool, engine, record_id, &config, now).await?;
        if !appended.is_empty() {
            engine
                .advance(record_id)
                .await
                .map_err(MirrorError::Outside)?;
        }
        if appended
            .iter()
            .any(|event| event.kind() == EventType::PullConflicted)
        {
            engine
                .write_status(record_id)
                .await
                .map_err(MirrorError::Outside)?;
        }
    }
    Ok(())
}

/// Reactions of the Tickets the given mirror items concern: what follows a sync.
pub async fn react_to_items(
    pool: &PgPool,
    engine: &dyn Engine,
    now: DateTime<Utc>,
    items: &[i64],
) -> Result<(), MirrorError> {
    let records = records_of_items(pool, items).await?;
    react_to_records(pool, engine, now, &records).await
}

/// Reactions of every open Ticket: the sweep that catches what no sync announced, such as an overdue
/// deployment.
pub async fn react_to_open_records(
    pool: &PgPool,
    engine: &dyn Engine,
    now: DateTime<Utc>,
) -> Result<(), MirrorError> {
    let records = open_records(pool).await?;
    react_to_records(pool, engine, now, &records).await
}

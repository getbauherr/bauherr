#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bauherr_core::events::Stage;
use bauherr_server::engine::Outside;
use bauherr_server::mirror::react_to_items;
use bauherr_server::store::records::StoredRecord;
use engine_support::{Rig, Wiring};
use sqlx::PgConnection;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::sync::Semaphore;

/// An advance that stops under its record lock, before it queues the run, until the test lets it go on.
struct HeldStart {
    arrived: Semaphore,
    gate: Semaphore,
}

#[async_trait]
impl Outside for HeldStart {
    async fn start_refusal(
        &self,
        _conn: &mut PgConnection,
        _stored: &StoredRecord,
        _stage: Stage,
    ) -> sqlx::Result<Option<String>> {
        self.arrived.add_permits(1);
        self.gate.acquire().await.unwrap().forget();
        Ok(None)
    }
}

#[sqlx::test]
async fn a_reaction_to_a_ticket_that_advances_leaves_the_advance_its_connections(
    options: PgPoolOptions,
    database: PgConnectOptions,
) {
    let options = options
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(2));
    let pool = options.connect_with(database).await.unwrap();
    let outside = Arc::new(HeldStart {
        arrived: Semaphore::new(0),
        gate: Semaphore::new(0),
    });
    let rig = Rig::with(pool.clone(), Wiring::Bare, outside.clone()).await;
    let id = rig.record().await;
    let item: i64 = sqlx::query_scalar("SELECT id FROM mirror_items WHERE kind = 'issue'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let now = rig.bench.app.state.clock.now();

    let engine = rig.engine.clone();
    let advance = tokio::spawn(async move { engine.advance(id).await });
    outside.arrived.acquire().await.unwrap().forget();
    let engine = rig.engine.clone();
    let react = tokio::spawn(async move { react_to_items(&pool, &engine, now, &[item]).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    outside.gate.add_permits(1);

    advance.await.unwrap().unwrap();
    react.await.unwrap().unwrap();
    assert_eq!(rig.view(id).await.types, ["run.started"]);
}

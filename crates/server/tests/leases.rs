#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

#[path = "leases/claim.rs"]
mod claim;
#[path = "leases/finish.rs"]
mod finish;
#[path = "leases/hold.rs"]
mod hold;
#[path = "leases/queue.rs"]
mod queue;
#[path = "store/support.rs"]
mod support;

use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_server::runs::leases::{ClaimInput, Claimed, Enqueued, NewRun, claim, enqueue};
use bauherr_server::store::records::create_record;
use bauherr_server::store::runs::{Run, RunStatus, read_run};
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::PgPool;

use common::World;

const BUILD: NewRun<'static> = NewRun {
    stage: Stage::Build,
    role: Role::Builder,
    fingerprint: "fp1",
};

fn t0() -> DateTime<Utc> {
    common::at(common::NOW)
}

fn later(ms: i64) -> DateTime<Utc> {
    t0() + TimeDelta::milliseconds(ms)
}

async fn queued_in(pool: &PgPool, workspace: i64, product: i64, number: i64) -> (i64, Run) {
    let mut conn = pool.acquire().await.unwrap();
    let record = create_record(&mut conn, &support::new_record(workspace, product, number))
        .await
        .unwrap()
        .id;
    let Enqueued::Created(run) = enqueue(&mut conn, record, &BUILD).await.unwrap() else {
        panic!("the record already has a run");
    };
    (record, run)
}

async fn queued(pool: &PgPool, world: &World, number: i64) -> (i64, Run) {
    queued_in(pool, world.workspace, world.product, number).await
}

fn builder(workspace: i64, now: DateTime<Utc>) -> ClaimInput<'static> {
    ClaimInput {
        workspace,
        role: Role::Builder,
        by: "agent-1",
        now,
        executor: None,
        client_session: None,
    }
}

async fn claim_builder(pool: &PgPool, world: &World, now: DateTime<Utc>) -> Option<Claimed> {
    claim(pool, &builder(world.workspace, now)).await.unwrap()
}

async fn claimed(pool: &PgPool, world: &World, number: i64) -> (i64, Claimed) {
    let (record, run) = queued(pool, world, number).await;
    let claimed = claim_builder(pool, world, t0()).await.unwrap();
    assert_eq!(claimed.run.id, run.id);
    (record, claimed)
}

async fn status_of(pool: &PgPool, run: i64) -> RunStatus {
    read_run(pool, run).await.unwrap().status
}

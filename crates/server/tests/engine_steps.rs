#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use bauherr_forge::ForgeError;
use bauherr_forge::fake::FakeForge;
use bauherr_server::engine::{MAX_ADVANCE_STEPS, Unwired};
use bauherr_server::state::{Merge, MergeError, MergeTarget};
use common::REPO;
use engine_support::{REVIEWER, Rig, VERIFIER, Wiring, review, until_blocked, verify};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::sync::Semaphore;
use writer_support::Bench;

/// A merge the forge refuses because the base moved on, every time: it commits to `main` first.
struct MovingBase {
    forge: Arc<FakeForge>,
    attempts: AtomicUsize,
    refusals: usize,
}

#[async_trait]
impl Merge for MovingBase {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        let nth = self.attempts.fetch_add(1, Ordering::SeqCst);
        if nth >= self.refusals {
            return Ok(format!("sha-{}", target.pr));
        }
        self.forge
            .commit(REPO, "main", &format!("main-{nth}.txt"), "moved")
            .unwrap();
        Err(MergeError::NotReady("the branch is behind main".to_owned()))
    }
}

#[sqlx::test]
async fn an_advance_gives_up_after_ten_steps_and_the_next_one_goes_on(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let merge = Arc::new(MovingBase {
        forge: bench.app.forge.clone(),
        attempts: AtomicUsize::new(0),
        refusals: MAX_ADVANCE_STEPS + 3,
    });
    let rig = Rig::build(
        bench,
        Wiring::Writer,
        Arc::new(Unwired),
        Some(merge.clone()),
    );
    let (id, pull) = rig.to_verify().await;
    rig.verdict(id, &pull, "p1", true).await;

    assert_eq!(merge.attempts.load(Ordering::SeqCst), MAX_ADVANCE_STEPS);
    let view = rig.view(id).await;
    assert_eq!(view.count("pull.updated"), MAX_ADVANCE_STEPS);
    assert_eq!(view.count("ship.merged"), 0);

    rig.engine.advance(id).await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.count("pull.updated"), MAX_ADVANCE_STEPS + 3);
    assert_eq!(view.count("ship.merged"), 1);
    assert_eq!(view.at().2.as_deref(), Some("result:result"));
}

/// A merge that is pending once, then waits until the test lets it through.
struct HeldMerge {
    attempts: AtomicUsize,
    gate: Semaphore,
}

#[async_trait]
impl Merge for HeldMerge {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        if self.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            let message = "not yet".to_owned();
            return Err(ForgeError::MergePending { message }.into());
        }
        self.gate.acquire().await.unwrap().forget();
        Ok(format!("sha-{}", target.pr))
    }
}

#[sqlx::test]
async fn a_second_advance_waits_for_the_first_and_starts_from_what_it_left(pool: PgPool) {
    let merge = Arc::new(HeldMerge {
        attempts: AtomicUsize::new(0),
        gate: Semaphore::new(0),
    });
    let bench = Bench::new(pool).await;
    let rig = Rig::build(bench, Wiring::Bare, Arc::new(Unwired), Some(merge.clone()));
    let (id, pull) = rig.to_verify().await;
    rig.verdict(id, &pull, "p1", true).await;
    assert_eq!(merge.attempts.load(Ordering::SeqCst), 1);

    let advance = |engine: bauherr_server::engine::Engine| {
        tokio::spawn(async move { engine.advance(id).await })
    };
    let first = advance(rig.engine.clone());
    while merge.attempts.load(Ordering::SeqCst) < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let second = advance(rig.engine.clone());
    until_blocked(rig.pool()).await;
    assert_eq!(rig.view(id).await.count("ship.merged"), 0);

    merge.gate.add_permits(2);
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    assert_eq!(
        merge.attempts.load(Ordering::SeqCst),
        2,
        "the second advance saw ship.merged"
    );
    let view = rig.view(id).await;
    assert_eq!(view.count("ship.merged"), 1);
    assert_eq!(view.at().2.as_deref(), Some("result:result"));
}

#[sqlx::test]
async fn a_call_whose_caller_stops_waiting_still_runs_to_its_end(pool: PgPool) {
    let merge = Arc::new(HeldMerge {
        attempts: AtomicUsize::new(0),
        gate: Semaphore::new(0),
    });
    let bench = Bench::new(pool).await;
    let rig = Rig::build(bench, Wiring::Bare, Arc::new(Unwired), Some(merge.clone()));
    let (id, pull) = rig.to_verify().await;
    rig.verdict(id, &pull, "p1", true).await;

    let merging = async {
        while merge.attempts.load(Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        done = rig.engine.advance(id) => panic!("the merge is held: {done:?}"),
        () = merging => {}
    }
    merge.gate.add_permits(1);

    for _ in 0..500 {
        if rig.view(id).await.card.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let view = rig.view(id).await;
    assert_eq!(view.count("ship.merged"), 1);
    assert_eq!(view.at().2.as_deref(), Some("result:result"));
}

#[sqlx::test]
async fn more_calls_at_once_than_the_pool_has_connections_all_finish(
    options: PgPoolOptions,
    database: PgConnectOptions,
) {
    let options = options
        .max_connections(3)
        .acquire_timeout(Duration::from_secs(5));
    let rig = Rig::new(options.connect_with(database).await.unwrap()).await;
    let mut ids = Vec::new();
    for _ in 0..4 {
        ids.push(rig.record().await);
    }

    let calls: Vec<_> = ids
        .iter()
        .chain(&ids)
        .map(|&id| {
            let engine = rig.engine.clone();
            tokio::spawn(async move { engine.advance(id).await })
        })
        .collect();
    for call in calls {
        call.await.unwrap().unwrap();
    }

    for id in ids {
        assert_eq!(rig.view(id).await.types, ["run.started"]);
    }
}

/// A merge that first ends the database session holding the record lock and is refused as behind.
struct LockLost {
    pool: PgPool,
    forge: Arc<FakeForge>,
    attempts: AtomicUsize,
}

#[async_trait]
impl Merge for LockLost {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        if self.attempts.fetch_add(1, Ordering::SeqCst) > 0 {
            return Ok(format!("sha-{}", target.pr));
        }
        sqlx::query(
            "SELECT pg_terminate_backend(pid) FROM pg_locks
             WHERE locktype = 'advisory' AND granted
               AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
        )
        .execute(&self.pool)
        .await
        .unwrap();
        self.forge
            .commit(REPO, "main", "moved.txt", "moved")
            .unwrap();
        Err(MergeError::NotReady("the branch is behind main".to_owned()))
    }
}

#[sqlx::test]
async fn an_advance_that_lost_its_lock_takes_no_further_step(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let merge = Arc::new(LockLost {
        pool: bench.app.pool.clone(),
        forge: bench.app.forge.clone(),
        attempts: AtomicUsize::new(0),
    });
    let rig = Rig::build(
        bench,
        Wiring::Writer,
        Arc::new(Unwired),
        Some(merge.clone()),
    );
    let (id, pull) = rig.to_verify().await;
    rig.accepted(id, REVIEWER, &review(&pull, "p1")).await;
    let proofs = rig.proofs(id).await;
    let claimed = rig.claim(VERIFIER, "exec-verifier").await;

    let submitted = rig
        .submit(&claimed, &verify(&pull, "p1", &proofs, true))
        .await;

    assert!(submitted.is_err(), "{submitted:?}");
    assert_eq!(merge.attempts.load(Ordering::SeqCst), 1);
    let view = rig.view(id).await;
    assert_eq!(
        (view.count("pull.updated"), view.count("ship.merged")),
        (1, 0)
    );

    rig.engine.advance(id).await.unwrap();
    assert_eq!(rig.view(id).await.count("ship.merged"), 1);
}

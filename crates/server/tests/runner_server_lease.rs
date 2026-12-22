#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod runner_server_support;
mod writer_support;

use std::time::Duration;

use bauherr_forge::fake::Op;
use bauherr_forge::{ForgeError, ForgeKind};
use bauherr_runner::{Beat, Lease, Proof, ProofKind, RunnerError, Server};
use bauherr_server::runs::runner::start;
use bauherr_server::store::runs::RunStatus;
use chrono::TimeDelta;
use common::{NOW, at};
use runner_server_support::{Desk, GIT_TOKEN, wrong_token};
use serde_json::{Value, json};
use sqlx::PgPool;
use writer_support::failing;

fn lost(result: Result<impl std::fmt::Debug, RunnerError>) -> String {
    match result {
        Err(RunnerError::LeaseLost(sentence)) => sentence,
        other => panic!("the lease was not lost: {other:?}"),
    }
}

#[sqlx::test]
async fn a_heartbeat_extends_the_lease_notes_the_step_and_adds_the_cost(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    desk.rig.bench.app.clock.advance(TimeDelta::minutes(10));
    let started = Beat {
        step: Some("the agent started".to_owned()),
        cost_micro_usd: 0,
    };
    desk.server.heartbeat(&lease, started).await.unwrap();
    let run = desk.run(&lease).await;
    assert_eq!(run.lease_expires_at, Some(at(NOW) + TimeDelta::minutes(40)));
    assert_eq!(
        run.steps,
        [json!({ "at": "2026-11-19T10:10:00.000Z", "text": "the agent started" })]
    );
    assert_eq!(run.cost_micro_usd, None);

    for cost_micro_usd in [1500, 500] {
        let spent = Beat {
            step: None,
            cost_micro_usd,
        };
        desk.server.heartbeat(&lease, spent).await.unwrap();
    }
    let run = desk.run(&lease).await;
    assert_eq!((run.steps.len(), run.cost_micro_usd), (1, Some(2000)));
}

#[sqlx::test]
async fn a_lost_lease_is_told_apart_and_changes_nothing(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    let before = desk.run(&lease).await;
    let beat = || Beat {
        step: Some("late".to_owned()),
        cost_micro_usd: 9,
    };

    let other = wrong_token(&lease);
    let said = lost(desk.server.heartbeat(&other, beat()).await);
    assert!(
        said.starts_with("The lease token does not belong to run"),
        "{said}"
    );
    lost(desk.server.git_token(&other).await);
    lost(desk.server.comments(&other).await);
    lost(desk.server.proofs(&other, vec![proof("c1")]).await);
    lost(desk.server.release(&other).await);
    assert_eq!(desk.run(&lease).await, before);
    assert!(desk.tools.handed_to.lock().unwrap().is_empty());

    sqlx::query("UPDATE stage_runs SET lease_expires_at = 'epoch' WHERE id = $1")
        .bind(lease.run_id)
        .execute(desk.pool())
        .await
        .unwrap();
    assert_eq!(
        lost(desk.server.heartbeat(&lease, Beat::default()).await),
        format!(
            "The lease of run {} is gone: nothing was pushed.",
            lease.run_id
        )
    );
    assert_eq!(
        desk.run(&lease).await.lease_expires_at,
        Some(at("1970-01-01T00:00:00Z")),
        "a lease that ran out is not extended by the check before the push"
    );

    desk.rig.engine.expire_runs().await.unwrap();
    assert_eq!(
        lost(desk.server.heartbeat(&lease, beat()).await),
        format!(
            "Run {} is expired, not claimed: stop working on it.",
            lease.run_id
        )
    );
}

#[sqlx::test]
async fn the_git_token_is_the_token_of_the_connection(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    assert_eq!(desk.server.git_token(&lease).await.unwrap(), GIT_TOKEN);
}

#[sqlx::test]
async fn waiting_comments_are_handed_to_the_run(pool: PgPool) {
    let desk = Desk::new(pool).await;
    desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    let comment = json!({ "id": 7, "text": "also sort by name" });
    desk.tools.comments.lock().unwrap().push(comment.clone());
    assert_eq!(desk.server.comments(&lease).await.unwrap(), [comment]);
    assert_eq!(
        desk.server.comments(&lease).await.unwrap(),
        Vec::<Value>::new()
    );
    assert_eq!(*desk.tools.handed_to.lock().unwrap(), [lease.run_id; 2]);
}

fn proof(criterion: &str) -> Proof {
    Proof {
        criterion: criterion.to_owned(),
        kind: ProofKind::Output,
        sha: "abc".to_owned(),
        body: Some("$ true\nexit code: 0\n\n".to_owned()),
        url: None,
        exit_code: Some(0),
    }
}

type ProofRow = (
    i64,
    i64,
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<i32>,
);

#[sqlx::test]
async fn proofs_are_stored_for_the_record_as_the_runners(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    let link = Proof {
        criterion: "c2".to_owned(),
        kind: ProofKind::Link,
        sha: "abc".to_owned(),
        body: None,
        url: Some("https://example.com/run/1".to_owned()),
        exit_code: None,
    };
    let ids = desk
        .server
        .proofs(&lease, vec![proof("c1"), link])
        .await
        .unwrap();
    let rows: Vec<ProofRow> = sqlx::query_as(
        "SELECT id, workspace_id, record_id, criterion, kind, source, sha, body, url, exit_code
         FROM proofs ORDER BY id",
    )
    .fetch_all(desk.pool())
    .await
    .unwrap();
    let workspace = desk.rig.bench.world.workspace;
    let row =
        |id: i64, criterion: &str, kind: &str, body: Option<&str>, url: Option<&str>, exit| {
            (
                id,
                workspace,
                record,
                criterion.to_owned(),
                kind.to_owned(),
                "runner".to_owned(),
                "abc".to_owned(),
                body.map(str::to_owned),
                url.map(str::to_owned),
                exit,
            )
        };
    assert_eq!(
        rows,
        [
            row(
                ids[0],
                "c1",
                "output",
                Some("$ true\nexit code: 0\n\n"),
                None,
                Some(0)
            ),
            row(
                ids[1],
                "c2",
                "link",
                None,
                Some("https://example.com/run/1"),
                None
            ),
        ]
    );
}

#[sqlx::test]
async fn a_released_run_goes_back_to_the_queue(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    desk.server.release(&lease).await.unwrap();
    assert_eq!(desk.run(&lease).await.status, RunStatus::Released);
    let view = desk.rig.view(record).await;
    assert_eq!(
        (view.count("run.released"), view.count("run.failed")),
        (1, 0)
    );
    assert_eq!(
        lost(desk.server.release(&lease).await),
        format!(
            "Run {} is released, not claimed: stop working on it.",
            lease.run_id
        )
    );
    let again: Lease = desk.claim().await.lease;
    assert_ne!(again.run_id, lease.run_id);
    assert_eq!(desk.run(&again).await.record_id, record);
}

#[sqlx::test]
async fn a_used_up_rate_limit_at_the_start_holds_the_connection_and_gives_the_run_back(
    pool: PgPool,
) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    let queued = desk.last_run(record).await;
    let reset = at(NOW) + TimeDelta::minutes(30);
    let limited = ForgeError::rate_limited(ForgeKind::Github, "GET", "/repos/x", 403, 0, reset);
    let forge = &desk.rig.bench.app.forge;
    forge.fail(failing(Op::GetRepository, limited, Some(1)));

    assert!(desk.server.claim().await.unwrap().is_none());
    let view = desk.rig.view(record).await;
    assert_eq!(
        (view.count("run.released"), view.count("run.failed")),
        (1, 0)
    );
    let run = bauherr_server::store::runs::read_run(desk.pool(), queued.id)
        .await
        .unwrap();
    assert_eq!(run.status, RunStatus::Released);
    let paused: Option<String> =
        sqlx::query_scalar("SELECT forge_limits->>'pausedUntil' FROM connections WHERE id = $1")
            .bind(desk.rig.bench.world.connection)
            .fetch_one(desk.pool())
            .await
            .unwrap();
    assert_eq!(paused.as_deref(), Some("2026-11-19T10:30:00.000Z"));
    assert_eq!(
        desk.parked(record).await.as_deref(),
        Some("GitHub limit reached, resumes at 10:30 UTC")
    );
    assert!(
        desk.server.claim().await.unwrap().is_none(),
        "nothing runs while the Connection is on hold"
    );
}

#[sqlx::test]
async fn the_pool_of_the_worker_takes_the_runs_of_the_queue_until_it_is_stopped(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    *desk.tools.pack_error.lock().unwrap() = Some("the pack could not be read".to_owned());
    let runs = start(&desk.rig.bench.app.state, desk.parts()).unwrap();
    let mut errors: Vec<Option<String>> = Vec::new();
    for _ in 0..500 {
        errors = sqlx::query_scalar(
            "SELECT error FROM stage_runs WHERE record_id = $1 AND status = 'failed'",
        )
        .bind(record)
        .fetch_all(desk.pool())
        .await
        .unwrap();
        if !errors.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    runs.stop().await;
    assert_eq!(
        errors.first(),
        Some(&Some("the pack could not be read".to_owned())),
        "the pool asked the queue at its start"
    );
}

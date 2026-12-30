use bauherr_core::events::{Actor, AppEvent, Closed, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_server::runs::leases::{
    ClaimInput, Executor, LEASE, NewRun, claim, claim_for_runner, enqueue, hash_of,
};
use bauherr_server::store::events::{NewEvent, append_event};
use bauherr_server::store::records::set_rank;
use bauherr_server::store::runs::RunStatus;
use serde_json::json;
use sqlx::PgPool;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::common::{self, World};
use crate::support::fresh;
use crate::{builder, claim_builder, later, queued, queued_in, t0};

async fn set_executor(pool: &PgPool, product: i64, executor: &str) {
    sqlx::query("UPDATE products SET executor = $2 WHERE id = $1")
        .bind(product)
        .bind(executor)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test]
async fn nothing_is_claimed_for_another_role_or_workspace(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let elsewhere = common::workspace(&pool, "beta").await;
    queued_in(&pool, elsewhere, world.product, 1001).await;

    assert_eq!(claim_builder(&pool, &world, t0()).await, None);
    let verifier = ClaimInput {
        role: Role::Verifier,
        ..builder(elsewhere, t0())
    };
    assert_eq!(claim(&pool, &verifier).await.unwrap(), None);
    assert!(
        claim(&pool, &builder(elsewhere, t0()))
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test]
async fn the_run_of_the_lowest_rank_goes_first_then_the_oldest(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, a) = queued(&pool, &world, 1001).await;
    let (_, b) = queued(&pool, &world, 1002).await;
    let (record, c) = queued(&pool, &world, 1003).await;
    set_rank(&pool, record, -1.0).await.unwrap();

    let mut order = Vec::new();
    for _ in 0..4 {
        order.push(
            claim_builder(&pool, &world, t0())
                .await
                .map(|claimed| claimed.run.id),
        );
    }

    assert_eq!(order, [Some(c.id), Some(a.id), Some(b.id), None]);
}

#[sqlx::test]
async fn a_claim_sets_the_lease_and_stores_only_the_hash_of_the_token(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let elsewhere = common::workspace(&pool, "beta").await;
    sqlx::query(
        "INSERT INTO agent_sessions (workspace_id, public_id, role, model)
         VALUES ($1, 'agent-1', 'builder', 'model-a'), ($2, 'agent-2', 'builder', 'model-b')",
    )
    .bind(world.workspace)
    .bind(elsewhere)
    .execute(&pool)
    .await
    .unwrap();
    let (_, first) = queued(&pool, &world, 1001).await;
    let (_, second) = queued(&pool, &world, 1002).await;

    let input = ClaimInput {
        client_session: Some("session-12345"),
        ..builder(world.workspace, t0())
    };
    let claimed = claim(&pool, &input).await.unwrap().unwrap();
    let stranger = ClaimInput {
        by: "agent-2",
        ..builder(world.workspace, t0())
    };
    let other = claim(&pool, &stranger).await.unwrap().unwrap();

    let run = &claimed.run;
    assert_eq!(
        (
            run.id,
            run.status,
            run.leased_by.as_deref(),
            run.model.as_deref()
        ),
        (
            first.id,
            RunStatus::Claimed,
            Some("agent-1"),
            Some("model-a")
        )
    );
    assert_eq!(run.lease_expires_at, Some(t0() + LEASE));
    assert_eq!(
        (other.run.id, other.run.model.as_deref()),
        (second.id, None)
    );
    let stored: (String, chrono::DateTime<chrono::Utc>, Option<String>) = sqlx::query_as(
        "SELECT lease_token_hash, started_at, client_session FROM stage_runs WHERE id = $1",
    )
    .bind(first.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        stored,
        (
            hash_of(claimed.token.expose()),
            t0(),
            Some("session-12345".to_owned())
        )
    );
    let token = claimed.token.expose();
    assert_eq!((token.len(), stored.0.len()), (64, 64));
    assert_ne!(stored.0, token);
    assert_ne!(claimed.token, other.token);
    assert!(!format!("{claimed:?}").contains(token));
}

#[sqlx::test]
async fn a_claim_passes_over_a_run_that_another_claim_is_taking_and_does_not_wait(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, a) = queued(&pool, &world, 1001).await;
    let (_, b) = queued(&pool, &world, 1002).await;
    let next = async || {
        let claimed = timeout(Duration::from_secs(5), claim_builder(&pool, &world, t0())).await;
        claimed
            .expect("the claim waits for the other one")
            .map(|claimed| claimed.run.id)
    };
    let mut first = pool.begin().await.unwrap();
    let taking = claim(&mut *first, &builder(world.workspace, t0()))
        .await
        .unwrap();
    assert_eq!(taking.map(|claimed| claimed.run.id), Some(a.id));

    assert_eq!(next().await, Some(b.id));
    assert_eq!(next().await, None);
    first.rollback().await.unwrap();

    assert_eq!(next().await, Some(a.id));
}

#[sqlx::test]
async fn claims_at_the_same_time_never_hand_out_a_run_twice(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut runs = Vec::new();
    for number in 0..6 {
        runs.push(queued(&pool, &world, 1001 + number).await.1.id);
    }
    let mut claims = JoinSet::new();
    for _ in 0..12 {
        let pool = pool.clone();
        claims.spawn(async move { claim_builder(&pool, &world, t0()).await });
    }

    let claimed = claims.join_all().await.into_iter().flatten();

    let mut got: Vec<i64> = claimed.map(|claimed| claimed.run.id).collect();
    got.sort_unstable();
    assert_eq!(got, runs);
}

#[sqlx::test]
async fn a_run_goes_to_the_executor_of_its_product_only(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let cases = [
        ("session", Executor::Runner, Executor::Session),
        ("runner", Executor::Session, Executor::Runner),
    ];
    for (number, (executor, other, own)) in (1001..).zip(cases) {
        set_executor(&pool, world.product, executor).await;
        let (_, run) = queued(&pool, &world, number).await;
        let by = |executor| ClaimInput {
            executor: Some(executor),
            ..builder(world.workspace, t0())
        };

        assert_eq!(claim(&pool, &by(other)).await.unwrap(), None, "{executor}");
        let claimed = claim(&pool, &by(own)).await.unwrap();
        assert_eq!(
            claimed.map(|claimed| claimed.run.id),
            Some(run.id),
            "{executor}"
        );
    }
}

#[sqlx::test]
async fn the_runner_takes_the_group_that_waits_longest_and_in_it_the_lowest_rank(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    set_executor(&pool, world.product, "runner").await;
    let sessions = common::product(&pool, world.workspace, "s").await;
    let elsewhere = common::workspace(&pool, "beta").await;
    let other = common::product(&pool, elsewhere, "q").await;
    set_executor(&pool, other, "runner").await;
    let (_, first) = queued(&pool, &world, 1001).await;
    let (ranked, second) = queued(&pool, &world, 1002).await;
    let (_, third) = queued_in(&pool, elsewhere, other, 1003).await;
    let (_, never) = queued_in(&pool, world.workspace, sessions, 1004).await;
    set_rank(&pool, ranked, 5.0).await.unwrap();
    let ages = [
        (first.id, "10:00"),
        (second.id, "09:00"),
        (third.id, "09:30"),
        (never.id, "08:00"),
    ];
    for (run, time) in ages {
        sqlx::query("UPDATE stage_runs SET created_at = ('2026-11-19T' || $2 || ':00Z')::timestamptz WHERE id = $1")
            .bind(run)
            .bind(time)
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut conn = pool.acquire().await.unwrap();

    let mut order = Vec::new();
    for _ in 0..4 {
        let claimed = claim_for_runner(&mut conn, t0()).await.unwrap();
        order.push(claimed.map(|claimed| (claimed.run.id, claimed.run.leased_by)));
    }

    let runner = Some("runner-builder".to_owned());
    assert_eq!(
        order,
        [
            Some((first.id, runner.clone())),
            Some((second.id, runner.clone())),
            Some((third.id, runner)),
            None,
        ]
    );
    assert_eq!(crate::status_of(&pool, never.id).await, RunStatus::Queued);
}

#[sqlx::test]
async fn a_run_of_a_closed_ticket_is_not_claimed_until_the_ticket_is_restored(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let closings = [
        AppEvent::TicketClosed {
            reason: Closed::Discarded,
            note: None,
        },
        AppEvent::IntakeClosed {
            reason: Closed::NotPlanned,
        },
        AppEvent::BriefDiscarded {},
    ];
    for (number, closing) in (1001..).zip(closings) {
        let (record, run) = queued(&pool, &world, number).await;
        let log = async |event: AppEvent| {
            let new = NewEvent {
                event,
                actor: Actor::Owner,
                actor_id: None,
            };
            append_event(&pool, record, &new).await.unwrap();
        };

        log(closing.clone()).await;
        assert_eq!(
            claim_builder(&pool, &world, t0()).await,
            None,
            "{closing:?}"
        );

        log(AppEvent::TicketRestored {}).await;
        let claimed = claim_builder(&pool, &world, later(1)).await;
        assert_eq!(
            claimed.map(|claimed| claimed.run.id),
            Some(run.id),
            "{closing:?}"
        );
    }
}

#[sqlx::test]
async fn a_run_of_a_ticket_that_is_done_is_never_claimed(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;
    let mut conn = pool.acquire().await.unwrap();
    let learn = NewRun {
        stage: Stage::Done,
        role: Role::Reviewer,
        fingerprint: "old",
    };
    enqueue(&mut conn, record, &learn).await.unwrap();
    sqlx::query("UPDATE records SET stage = 'done' WHERE id = $1")
        .bind(record)
        .execute(&pool)
        .await
        .unwrap();

    let reviewer = ClaimInput {
        role: Role::Reviewer,
        ..builder(world.workspace, t0())
    };

    assert_eq!(claim(&pool, &reviewer).await.unwrap(), None);
    let steps: serde_json::Value =
        sqlx::query_scalar("SELECT steps FROM stage_runs WHERE record_id = $1")
            .bind(record)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(steps, json!([]));
}

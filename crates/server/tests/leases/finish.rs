use bauherr_server::store::runs::{
    Finish, RunStatus, add_cost, finish_run, mark_refused, read_run,
};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::World;
use crate::support::refusal;
use crate::{claimed, later, queued};

fn ended(run: i64) -> String {
    format!("RunNotClaimed: Run {run} is no longer claimed: it was released or finished.")
}

async fn finished_at(pool: &PgPool, run: i64) -> Option<DateTime<Utc>> {
    sqlx::query_scalar("SELECT finished_at FROM stage_runs WHERE id = $1")
        .bind(run)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_claimed_run_ends_as_submitted_with_its_result_or_as_failed_with_the_reason(
    pool: PgPool,
) {
    let world = World::seed(&pool, "alpha").await;
    let (_, accepted) = claimed(&pool, &world, 1001).await;
    let (_, broken) = claimed(&pool, &world, 1002).await;
    let result = json!({ "pr": 12, "headSha": "abc" });

    finish_run(&pool, accepted.run.id, Finish::Submitted(&result), later(9))
        .await
        .unwrap();
    finish_run(
        &pool,
        broken.run.id,
        Finish::Failed("the run failed"),
        later(10),
    )
    .await
    .unwrap();

    let submitted = read_run(&pool, accepted.run.id).await.unwrap();
    assert_eq!(
        (submitted.status, &submitted.result, submitted.error),
        (RunStatus::Submitted, &result, None)
    );
    assert_eq!(finished_at(&pool, accepted.run.id).await, Some(later(9)));
    let failed = read_run(&pool, broken.run.id).await.unwrap();
    assert_eq!(
        (failed.status, failed.result, failed.error.as_deref()),
        (RunStatus::Failed, Value::Null, Some("the run failed"))
    );
    assert_eq!(finished_at(&pool, broken.run.id).await, Some(later(10)));
}

#[sqlx::test]
async fn a_run_that_is_not_claimed_cannot_be_finished_or_marked(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, done) = claimed(&pool, &world, 1001).await;
    let (_, waiting) = queued(&pool, &world, 1002).await;
    finish_run(&pool, done.run.id, Finish::Failed("x"), later(1))
        .await
        .unwrap();

    for run in [waiting.id, done.run.id, 987_654] {
        let result = json!({});
        assert_eq!(
            refusal(finish_run(&pool, run, Finish::Submitted(&result), later(2)).await),
            ended(run)
        );
        assert_eq!(refusal(mark_refused(&pool, run).await), ended(run));
    }
    assert_eq!(read_run(&pool, waiting.id).await.unwrap(), waiting);
    assert_eq!(
        refusal(read_run(&pool, 987_654).await),
        "RunNotFound: Run 987654 does not exist: check the id."
    );
}

#[sqlx::test]
async fn a_refused_result_uses_up_the_one_attempt_to_correct_it(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, held) = claimed(&pool, &world, 1001).await;
    assert_eq!(held.run.attempt, 0);

    mark_refused(&pool, held.run.id).await.unwrap();

    let run = read_run(&pool, held.run.id).await.unwrap();
    assert_eq!((run.attempt, run.status), (1, RunStatus::Claimed));
}

#[sqlx::test]
async fn cost_adds_up_while_the_run_is_claimed(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let (_, held) = claimed(&pool, &world, 1001).await;
    let (_, waiting) = queued(&pool, &world, 1002).await;
    assert_eq!(held.run.cost_micro_usd, None);

    add_cost(&pool, held.run.id, 1_250_000).await.unwrap();
    add_cost(&pool, held.run.id, 750_000).await.unwrap();
    add_cost(&pool, waiting.id, 5).await.unwrap();
    finish_run(&pool, held.run.id, Finish::Failed("x"), later(1))
        .await
        .unwrap();
    add_cost(&pool, held.run.id, 99).await.unwrap();

    assert_eq!(
        read_run(&pool, held.run.id).await.unwrap().cost_micro_usd,
        Some(2_000_000)
    );
    assert_eq!(
        read_run(&pool, waiting.id).await.unwrap().cost_micro_usd,
        None
    );
}

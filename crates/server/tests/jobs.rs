#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use bauherr_server::jobs::{self, Job, NewJob, SCHEDULES};
use chrono::TimeDelta;
use common::{NOW, at};
use serde_json::{Value, json};
use sqlx::PgPool;

const LEASE: TimeDelta = TimeDelta::minutes(2);

fn job<'a>(kind: &'a str, key: Option<&'a str>, payload: Value) -> NewJob<'a> {
    NewJob {
        kind,
        payload,
        supersede_key: key,
        run_at: at(NOW),
    }
}

async fn rows(pool: &PgPool) -> Vec<(i64, String, Value)> {
    sqlx::query_as("SELECT id, status, payload FROM jobs ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn one_job_is_never_claimed_twice(pool: PgPool) {
    let id = jobs::enqueue(&pool, &job("mirror-item", None, json!({ "item": 1 })))
        .await
        .unwrap();
    let now = at(NOW);

    let claims = tokio::join!(
        jobs::claim(&pool, now, LEASE),
        jobs::claim(&pool, now, LEASE),
        jobs::claim(&pool, now, LEASE),
        jobs::claim(&pool, now, LEASE),
    );
    let won: Vec<Job> = [claims.0, claims.1, claims.2, claims.3]
        .into_iter()
        .filter_map(Result::unwrap)
        .collect();

    assert_eq!(won.len(), 1);
    assert_eq!((won[0].id, won[0].attempts), (id, 1));
    assert_eq!(won[0].locked_until, now + LEASE);
    assert_eq!(jobs::claim(&pool, now, LEASE).await.unwrap(), None);
}

#[sqlx::test]
async fn jobs_are_claimed_when_due_oldest_first(pool: PgPool) {
    let now = at(NOW);
    let later = NewJob {
        run_at: now + TimeDelta::minutes(10),
        ..job("later", None, json!({}))
    };
    jobs::enqueue(&pool, &later).await.unwrap();
    let second = jobs::enqueue(&pool, &job("second", None, json!({})))
        .await
        .unwrap();
    let first = NewJob {
        run_at: now - TimeDelta::minutes(1),
        ..job("first", None, json!({}))
    };
    let first = jobs::enqueue(&pool, &first).await.unwrap();

    let claimed = [
        jobs::claim(&pool, now, LEASE).await.unwrap().map(|j| j.id),
        jobs::claim(&pool, now, LEASE).await.unwrap().map(|j| j.id),
        jobs::claim(&pool, now, LEASE).await.unwrap().map(|j| j.id),
    ];
    assert_eq!(claimed, [Some(first), Some(second), None]);
}

#[sqlx::test]
async fn a_job_whose_lease_ran_out_is_claimed_again_and_the_old_claim_is_void(pool: PgPool) {
    jobs::enqueue(&pool, &job("mirror-item", None, json!({})))
        .await
        .unwrap();
    let now = at(NOW);
    let dead = jobs::claim(&pool, now, LEASE).await.unwrap().unwrap();

    assert_eq!(jobs::claim(&pool, now + LEASE, LEASE).await.unwrap(), None);
    let after = now + LEASE + TimeDelta::seconds(1);
    let taken_over = jobs::claim(&pool, after, LEASE).await.unwrap().unwrap();

    assert_eq!((taken_over.id, taken_over.attempts), (dead.id, 2));
    assert!(!jobs::complete(&pool, &dead).await.unwrap());
    assert!(!jobs::fail(&pool, &dead, "too late", after).await.unwrap());
    assert!(jobs::complete(&pool, &taken_over).await.unwrap());
    assert_eq!(rows(&pool).await, vec![]);
}

#[sqlx::test]
async fn a_queued_job_is_replaced_by_a_later_one_with_the_same_key(pool: PgPool) {
    let first = jobs::enqueue(
        &pool,
        &job("mirror-item", Some("item:7"), json!({ "v": 1 })),
    )
    .await
    .unwrap();
    let second = jobs::enqueue(
        &pool,
        &job("mirror-item", Some("item:7"), json!({ "v": 2 })),
    )
    .await
    .unwrap();
    let other = jobs::enqueue(
        &pool,
        &job("mirror-item", Some("item:8"), json!({ "v": 3 })),
    )
    .await
    .unwrap();
    jobs::enqueue(&pool, &job("mirror-item", None, json!({ "v": 4 })))
        .await
        .unwrap();
    jobs::enqueue(&pool, &job("mirror-item", None, json!({ "v": 4 })))
        .await
        .unwrap();

    assert_eq!(first, second);
    assert_ne!(first, other);
    let payloads: Vec<Value> = rows(&pool).await.into_iter().map(|row| row.2).collect();
    assert_eq!(
        payloads,
        vec![
            json!({ "v": 2 }),
            json!({ "v": 3 }),
            json!({ "v": 4 }),
            json!({ "v": 4 })
        ]
    );
}

#[sqlx::test]
async fn a_running_job_is_not_replaced_a_new_one_queues_behind_it(pool: PgPool) {
    let now = at(NOW);
    jobs::enqueue(
        &pool,
        &job("mirror-item", Some("item:7"), json!({ "v": 1 })),
    )
    .await
    .unwrap();
    let running = jobs::claim(&pool, now, LEASE).await.unwrap().unwrap();
    let queued = jobs::enqueue(
        &pool,
        &job("mirror-item", Some("item:7"), json!({ "v": 2 })),
    )
    .await
    .unwrap();

    assert_ne!(running.id, queued);
    assert_eq!(running.payload, json!({ "v": 1 }));
    assert_eq!(
        rows(&pool).await,
        vec![
            (running.id, "running".to_owned(), json!({ "v": 1 })),
            (queued, "queued".to_owned(), json!({ "v": 2 })),
        ]
    );
}

#[sqlx::test]
async fn a_failed_job_stays_with_its_error_and_is_not_claimed_again(pool: PgPool) {
    let now = at(NOW);
    jobs::enqueue(&pool, &job("mirror-item", Some("item:7"), json!({})))
        .await
        .unwrap();
    let claimed = jobs::claim(&pool, now, LEASE).await.unwrap().unwrap();

    assert!(
        jobs::fail(&pool, &claimed, "GitHub GET /x -> 500: boom", now)
            .await
            .unwrap()
    );

    let stored: (String, Option<String>, bool) =
        sqlx::query_as("SELECT status, last_error, locked_until IS NULL FROM jobs WHERE id = $1")
            .bind(claimed.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        stored,
        (
            "failed".to_owned(),
            Some("GitHub GET /x -> 500: boom".to_owned()),
            true
        )
    );
    let much_later = now + TimeDelta::days(1);
    assert_eq!(jobs::claim(&pool, much_later, LEASE).await.unwrap(), None);
}

#[sqlx::test]
async fn a_schedule_is_stale_when_its_last_completion_is_too_long_ago(pool: PgPool) {
    let start = at(NOW);
    let stale = |now| jobs::stale_schedules(&pool, now);
    assert_eq!(
        stale(start + TimeDelta::days(30)).await.unwrap(),
        Vec::<&str>::new()
    );

    for schedule in SCHEDULES {
        jobs::start_schedule(&pool, schedule.name, start)
            .await
            .unwrap();
        jobs::finish_schedule(&pool, schedule.name, start, None)
            .await
            .unwrap();
    }
    assert_eq!(
        stale(start + TimeDelta::minutes(5)).await.unwrap(),
        Vec::<&str>::new()
    );
    assert_eq!(
        stale(start + TimeDelta::minutes(6)).await.unwrap(),
        [
            "reclaim-jobs",
            "resync-knowledge",
            "watch-gateway",
            "expire-runs",
            "sync-mirror",
            "intake-sweep",
            "advance-releases"
        ]
    );

    let later = start + TimeDelta::minutes(160);
    for schedule in SCHEDULES.iter().filter(|s| s.cron == "0 * * * * *") {
        jobs::start_schedule(&pool, schedule.name, later)
            .await
            .unwrap();
        jobs::finish_schedule(&pool, schedule.name, later, None)
            .await
            .unwrap();
    }
    assert_eq!(
        stale(later).await.unwrap(),
        ["refresh-prices", "measure-cost"]
    );
}

#[sqlx::test]
async fn a_schedule_that_only_fails_or_never_finishes_becomes_stale(pool: PgPool) {
    let start = at(NOW);
    jobs::start_schedule(&pool, "expire-runs", start)
        .await
        .unwrap();
    jobs::start_schedule(&pool, "sync-mirror", start)
        .await
        .unwrap();
    jobs::finish_schedule(&pool, "sync-mirror", start, None)
        .await
        .unwrap();

    let later = start + TimeDelta::minutes(4);
    jobs::start_schedule(&pool, "sync-mirror", later)
        .await
        .unwrap();
    jobs::finish_schedule(&pool, "sync-mirror", later, Some("forge down"))
        .await
        .unwrap();

    let never_finished: (bool, bool) = sqlx::query_as(
        "SELECT last_finished_at IS NULL, first_started_at = last_started_at FROM schedules
         WHERE name = 'expire-runs'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(never_finished, (true, true));
    let seen: (Option<String>, bool) = sqlx::query_as(
        "SELECT last_error, last_finished_at = first_started_at AND first_started_at < last_started_at
         FROM schedules WHERE name = 'sync-mirror'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(seen, (Some("forge down".to_owned()), true));
    assert_eq!(
        jobs::stale_schedules(&pool, start + TimeDelta::minutes(6))
            .await
            .unwrap(),
        ["expire-runs", "sync-mirror"]
    );

    let recovered = start + TimeDelta::minutes(7);
    jobs::finish_schedule(&pool, "sync-mirror", recovered, None)
        .await
        .unwrap();
    let error: Option<String> =
        sqlx::query_scalar("SELECT last_error FROM schedules WHERE name = 'sync-mirror'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(error, None);
    assert_eq!(
        jobs::stale_schedules(&pool, recovered).await.unwrap(),
        ["expire-runs"]
    );
}

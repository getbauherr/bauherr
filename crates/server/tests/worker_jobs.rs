#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod worker_support;

use axum::http::StatusCode;
use bauherr_server::jobs::{self, Handlers, NO_HANDLER, NO_PROGRESS, Worker};
use bauherr_server::state::AppState;
use chrono::TimeDelta;
use common::{NOW, TestApp, account, at, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;
use worker_support::{Calls, Logs, errors, job};

#[sqlx::test]
async fn a_tick_works_the_queue_a_finished_job_goes_and_a_failed_one_stays_with_its_error(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let now = at(NOW);
    for new in [
        job("mirror-item", json!({ "item": 1 }), now),
        job("mirror-item", json!({ "item": 2 }), now),
        job("no-such-kind", json!({}), now),
        job(
            "mirror-item",
            json!({ "item": 3 }),
            now + TimeDelta::minutes(10),
        ),
    ] {
        jobs::enqueue(&app.pool, &new).await.unwrap();
    }
    let seen = Calls::default();
    let handlers = Handlers::default().register("mirror-item", {
        let seen = seen.clone();
        move |_, payload: Value| {
            let seen = seen.clone();
            async move {
                seen.note(payload.clone());
                if payload["item"] == 2 {
                    return Err("the forge is down".into());
                }
                Ok(())
            }
        }
    });
    let worker = Worker::new(app.state.clone(), handlers);

    let tick = worker.tick().await.unwrap();

    assert_eq!(tick.jobs, 3);
    assert_eq!(seen.seen(), [json!({ "item": 1 }), json!({ "item": 2 })]);
    let rows: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT kind, status, last_error FROM jobs ORDER BY id")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    let row = |kind: &str, status: &str, error: Option<&str>| {
        (kind.to_owned(), status.to_owned(), error.map(str::to_owned))
    };
    assert_eq!(
        rows,
        [
            row("mirror-item", "failed", Some("the forge is down")),
            row("no-such-kind", "failed", Some(NO_HANDLER)),
            row("mirror-item", "queued", None),
        ]
    );
    assert_eq!(worker.tick().await.unwrap().jobs, 0);
}

#[sqlx::test]
async fn a_tick_takes_at_most_ten_jobs(pool: PgPool) {
    let app = TestApp::new(pool);
    for item in 0..12 {
        jobs::enqueue(
            &app.pool,
            &job("mirror-item", json!({ "item": item }), at(NOW)),
        )
        .await
        .unwrap();
    }
    let worker = Worker::new(
        app.state.clone(),
        Calls::default().handlers(&["mirror-item"]),
    );

    assert_eq!(worker.tick().await.unwrap().jobs, 10);
    assert_eq!(worker.tick().await.unwrap().jobs, 2);
}

#[sqlx::test]
async fn a_job_that_lost_its_lease_three_times_is_given_up_one_that_lost_it_twice_runs(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let mut ids = Vec::new();
    for (item, attempts) in [("lost", 3), ("twice", 2)] {
        let id = jobs::enqueue(
            &app.pool,
            &job("mirror-item", json!({ "item": item }), at(NOW)),
        )
        .await
        .unwrap();
        sqlx::query(
            "UPDATE jobs SET status = 'running', attempts = $2, locked_until = $3 WHERE id = $1",
        )
        .bind(id)
        .bind(attempts)
        .bind(at(NOW) - TimeDelta::seconds(1))
        .execute(&app.pool)
        .await
        .unwrap();
        ids.push(id);
    }
    let lost = ids[0];
    let calls = Calls::default();
    let worker = Worker::new(app.state.clone(), calls.handlers(&["mirror-item"]));
    let (logs, _guard) = Logs::capture();

    assert_eq!(worker.tick().await.unwrap().jobs, 1);

    let logged = logs.text();
    assert!(
        logged.contains(&format!(
            "WARN bauherr_server::jobs::worker: reclaimed stale job job={lost} kind=\"mirror-item\""
        )),
        "{logged}"
    );
    assert_eq!(logged.lines().count(), 1, "{logged}");
    assert_eq!(calls.seen(), [json!({ "item": "twice" })]);
    let rows: Vec<(i64, String, Option<String>)> =
        sqlx::query_as("SELECT id, status, last_error FROM jobs")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [(lost, "failed".to_owned(), Some(NO_PROGRESS.to_owned()))]
    );
}

#[sqlx::test]
async fn a_job_whose_claim_went_to_another_worker_is_left_to_it_and_logged(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut ids = Vec::new();
    for item in ["done", "failing"] {
        let new = job("mirror-item", json!(item), at(NOW));
        ids.push(jobs::enqueue(&app.pool, &new).await.unwrap());
    }
    let taken_over =
        Handlers::default().register("mirror-item", |state: AppState, payload| async move {
            sqlx::query("UPDATE jobs SET attempts = attempts + 1 WHERE payload = $1")
                .bind(&payload)
                .execute(&state.pool)
                .await?;
            if payload == "failing" {
                return Err("the forge is down".into());
            }
            Ok(())
        });
    let worker = Worker::new(app.state.clone(), taken_over);
    let (logs, _guard) = Logs::capture();

    assert_eq!(worker.tick().await.unwrap().jobs, 2);

    let rows: Vec<(String, i32, Option<String>)> =
        sqlx::query_as("SELECT status, attempts, last_error FROM jobs ORDER BY id")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [
            ("running".to_owned(), 2, None),
            ("running".to_owned(), 2, None)
        ]
    );
    let logged = logs.text();
    for id in ids {
        let line = format!(
            "WARN bauherr_server::jobs::worker: job lost its claim job={id} kind=\"mirror-item\""
        );
        assert!(logged.contains(&line), "{logged}");
    }
}

#[sqlx::test]
async fn the_standard_handlers_cover_what_this_build_has_code_for(pool: PgPool) {
    assert_eq!(
        Handlers::standard().open(),
        [
            "expire-runs",
            "sync-mirror",
            "intake-sweep",
            "check-readiness",
            "advance-releases",
            "mirror-item"
        ]
    );

    let app = TestApp::with_flags(pool, &["--prices-refresh", "0"]);
    let pool = &app.pool;
    let person = account(pool, "b@example.com", "bauherr").await;
    let live = app.session(person).await;
    sqlx::query("INSERT INTO sessions (token_hash, account_id, created_at, expires_at) VALUES ($1, $2, $3, $3)")
        .bind("0".repeat(64))
        .bind(person)
        .bind(at(NOW))
        .execute(pool)
        .await
        .unwrap();
    for (error, failed_at) in [
        ("old", at("2026-11-13T03:59:59Z")),
        ("recent", at("2026-11-13T04:00:00Z")),
    ] {
        sqlx::query("INSERT INTO jobs (kind, status, last_error, updated_at) VALUES ('mirror-item', 'failed', $1, $2)")
            .bind(error)
            .bind(failed_at)
            .execute(pool)
            .await
            .unwrap();
    }
    let (gone, kept) = (workspace(pool, "gone").await, workspace(pool, "kept").await);
    sqlx::query("UPDATE workspaces SET archived_at = $2, purge_at = $3 WHERE id = $1")
        .bind(gone)
        .bind(at(NOW))
        .bind(at("2026-11-20T03:00:00Z"))
        .execute(pool)
        .await
        .unwrap();
    let worker = Worker::new(app.state.clone(), Handlers::standard());
    app.clock.set(at("2026-11-20T04:00:00Z"));

    worker.tick().await.unwrap();

    let failed: Vec<(String, Option<String>)> = errors(pool)
        .await
        .into_iter()
        .filter(|(_, error)| error.as_deref() != Some(NO_HANDLER))
        .collect();
    let ok = |name: &str| (name.to_owned(), None);
    assert_eq!(
        failed,
        [
            ok("measure-cost"),
            ok("prune-request-logs"),
            ok("purge-workspaces"),
            ok("reclaim-jobs"),
            ok("refresh-prices"),
            ok("resync-knowledge"),
            ok("watch-gateway"),
        ]
    );
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(sessions, 1);
    assert_eq!(app.get_as(&live, "/api/me").await.status, StatusCode::OK);
    let jobs_left: Vec<String> = sqlx::query_scalar("SELECT last_error FROM jobs")
        .fetch_all(pool)
        .await
        .unwrap();
    assert_eq!(jobs_left, ["recent"]);
    let workspaces: Vec<i64> = sqlx::query_scalar("SELECT id FROM workspaces")
        .fetch_all(pool)
        .await
        .unwrap();
    assert_eq!(workspaces, [kept]);
}

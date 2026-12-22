#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod worker_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use bauherr_server::jobs::{self, Handlers, NO_HANDLER, Tick, Worker};
use chrono::{DateTime, TimeDelta, Utc};
use common::{NOW, TestApp, at};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::Notify;
use worker_support::{Calls, MINUTELY, errors, every_schedule, job};

#[sqlx::test]
async fn a_tick_starts_the_schedules_that_are_due_and_no_other(pool: PgPool) {
    let app = TestApp::new(pool);
    let calls = Calls::default();
    let worker = Worker::new(app.state.clone(), calls.handlers(&every_schedule()));
    let started = |tick: Tick| tick.schedules;

    assert_eq!(worker.tick().await.unwrap(), Tick::default());
    app.clock.advance(TimeDelta::seconds(59));
    assert_eq!(worker.tick().await.unwrap(), Tick::default());

    app.clock.advance(TimeDelta::seconds(1));
    assert_eq!(started(worker.tick().await.unwrap()), MINUTELY);
    assert_eq!(calls.seen(), MINUTELY.map(|name| json!(name)));
    assert_eq!(worker.tick().await.unwrap(), Tick::default());

    app.clock.set(at("2026-11-19T10:05:03Z"));
    let mut with_cost = MINUTELY.to_vec();
    with_cost.push("measure-cost");
    assert_eq!(started(worker.tick().await.unwrap()), with_cost);

    app.clock.set(at("2026-11-19T10:07:00Z"));
    let mut with_prices = MINUTELY.to_vec();
    with_prices.insert(3, "refresh-prices");
    assert_eq!(started(worker.tick().await.unwrap()), with_prices);

    app.clock.set(at("2026-11-20T04:00:00Z"));
    let nightly: Vec<_> = every_schedule()
        .into_iter()
        .filter(|name| *name != "check-readiness")
        .collect();
    assert_eq!(started(worker.tick().await.unwrap()), nightly);

    let rows: Vec<(String, DateTime<Utc>, Option<String>)> = sqlx::query_as(
        "SELECT name, last_started_at, last_error FROM schedules WHERE name IN ('reclaim-jobs', 'check-readiness')",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [("reclaim-jobs".to_owned(), at("2026-11-20T04:00:00Z"), None)]
    );
}

#[sqlx::test]
async fn while_one_worker_ticks_another_starts_no_schedule(pool: PgPool) {
    let app = TestApp::new(pool);
    app.clock.advance(TimeDelta::minutes(1));
    let (entered, gate) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let slow = Handlers::default().register("reclaim-jobs", {
        let (entered, gate) = (entered.clone(), gate.clone());
        move |_, _| {
            let (entered, gate) = (entered.clone(), gate.clone());
            async move {
                entered.notify_one();
                gate.notified().await;
                Ok(())
            }
        }
    });
    let first = Arc::new(Worker::new(app.state.clone(), slow));
    let ticking = tokio::spawn({
        let first = first.clone();
        async move { first.tick().await }
    });
    entered.notified().await;

    let calls = Calls::default();
    let second = Worker::new(app.state.clone(), calls.handlers(&every_schedule()));
    let shut_out = second.tick().await.unwrap();
    assert_eq!(
        shut_out,
        Tick {
            locked_out: true,
            ..Tick::default()
        }
    );
    assert_eq!(calls.seen(), Vec::<Value>::new());

    gate.notify_one();
    assert_eq!(ticking.await.unwrap().unwrap().schedules, MINUTELY);
    assert_eq!(second.tick().await.unwrap(), Tick::default());
}

#[sqlx::test]
async fn a_schedule_that_fails_crashes_never_ends_or_has_no_handler_records_why(pool: PgPool) {
    let app = TestApp::new(pool);
    app.clock.advance(TimeDelta::minutes(1));
    let calls = Calls::default();
    let handlers = calls
        .handlers(&["expire-runs"])
        .register("reclaim-jobs", |_, _| async {
            Err("GitHub GET /x -> 500: boom".into())
        })
        .register("resync-knowledge", |_, _| async { panic!("out of ideas") })
        .register("watch-gateway", |_, _| std::future::pending());
    let mut worker = Worker::new(app.state.clone(), handlers);
    worker.handler_timeout = Duration::from_millis(50);

    assert_eq!(worker.tick().await.unwrap().schedules, MINUTELY);

    let mut recorded = errors(&app.pool).await;
    let crashed = recorded.remove(4);
    assert_eq!(crashed.0, "resync-knowledge");
    let crash = crashed.1.unwrap();
    assert!(
        crash.starts_with("crashed: ") && crash.contains("out of ideas"),
        "{crash}"
    );
    let no_handler = Some(NO_HANDLER.to_owned());
    assert_eq!(
        recorded,
        [
            ("advance-releases".to_owned(), no_handler.clone()),
            ("expire-runs".to_owned(), None),
            ("intake-sweep".to_owned(), no_handler.clone()),
            (
                "reclaim-jobs".to_owned(),
                Some("GitHub GET /x -> 500: boom".to_owned())
            ),
            ("sync-mirror".to_owned(), no_handler),
            (
                "watch-gateway".to_owned(),
                Some("timed out after 50ms".to_owned())
            ),
        ]
    );
    assert_eq!(calls.seen(), [json!("expire-runs")]);
}

#[sqlx::test]
async fn a_schedule_that_is_started_every_minute_and_never_completes_turns_health_stale(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let handled: Vec<_> = every_schedule()
        .into_iter()
        .filter(|name| !["expire-runs", "sync-mirror"].contains(name))
        .collect();
    let calls = Calls::default();
    let handlers = calls
        .handlers(&handled)
        .register("expire-runs", |_, _| async { Err("no engine".into()) });
    let worker = Worker::new(app.state.clone(), handlers);

    for _ in 0..6 {
        app.clock.advance(TimeDelta::minutes(1));
        worker.tick().await.unwrap();
    }
    assert_eq!(app.get("/api/health").await.status, StatusCode::OK);

    app.clock.advance(TimeDelta::minutes(1));
    worker.tick().await.unwrap();
    let health = app.get("/api/health").await;
    assert_eq!(health.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        health.json()["stale"],
        json!(["expire-runs", "sync-mirror"])
    );

    let repaired = Worker::new(app.state.clone(), calls.handlers(&every_schedule()));
    app.clock.advance(TimeDelta::minutes(1));
    repaired.tick().await.unwrap();
    let health = app.get("/api/health").await;
    assert_eq!(
        (health.status, health.json()["ok"].clone()),
        (StatusCode::OK, json!(true))
    );
}

#[sqlx::test]
async fn stopping_lets_the_running_handler_finish_and_starts_no_other(pool: PgPool) {
    let app = TestApp::new(pool);
    app.clock.advance(TimeDelta::minutes(1));
    jobs::enqueue(&app.pool, &job("mirror-item", json!({}), at(NOW)))
        .await
        .unwrap();
    let (entered, gate) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let finished = Arc::new(AtomicBool::new(false));
    let calls = Calls::default();
    let mut others = every_schedule();
    others.remove(0);
    others.push("mirror-item");
    let handlers = calls.handlers(&others).register("reclaim-jobs", {
        let (entered, gate, finished) = (entered.clone(), gate.clone(), finished.clone());
        move |_, _| {
            let (entered, gate, finished) = (entered.clone(), gate.clone(), finished.clone());
            async move {
                entered.notify_one();
                gate.notified().await;
                finished.store(true, Ordering::SeqCst);
                Ok(())
            }
        }
    });
    let mut worker = Worker::new(app.state.clone(), handlers);
    worker.tick_every = Duration::from_millis(5);
    let worker = Arc::new(worker);
    let running = tokio::spawn({
        let worker = worker.clone();
        async move { worker.run().await }
    });
    entered.notified().await;

    worker.stop();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!running.is_finished());
    gate.notify_one();
    running.await.unwrap();

    assert!(finished.load(Ordering::SeqCst));
    assert_eq!(calls.seen(), Vec::<Value>::new());
    assert_eq!(errors(&app.pool).await, [("reclaim-jobs".to_owned(), None)]);
}

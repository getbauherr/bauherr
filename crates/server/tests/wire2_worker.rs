#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bauherr_server::jobs::{Handlers, JOB_KINDS, SCHEDULES};
use mirror_support::Mirror;
use sqlx::PgPool;

const PATIENCE: Duration = Duration::from_secs(30);

#[test]
fn every_schedule_and_job_kind_has_a_handler() {
    assert_eq!(SCHEDULES.len(), 12);
    assert_eq!(JOB_KINDS, ["mirror-item"]);
    assert_eq!(Handlers::standard().open(), Vec::<&str>::new());
}

async fn database_url(pool: &PgPool) -> String {
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(pool)
        .await
        .unwrap();
    let mut url = reqwest::Url::parse(&std::env::var("DATABASE_URL").unwrap()).unwrap();
    url.set_path(&name);
    url.to_string()
}

#[sqlx::test]
async fn the_worker_claims_a_queued_run_of_a_runner_product_and_ends_cleanly(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let pool = &m.app.pool;
    sqlx::query("UPDATE products SET executor = 'runner' WHERE id = $1")
        .bind(m.world.product)
        .execute(pool)
        .await
        .unwrap();
    let record = m.ticket(7).await;
    m.app.state.engine.advance(record).await.unwrap();
    let (run, status): (i64, String) =
        sqlx::query_as("SELECT id, status FROM stage_runs WHERE record_id = $1")
            .bind(record)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(status, "queued");

    let mut worker = Command::new(env!("CARGO_BIN_EXE_bauherr"))
        .arg("worker")
        .env("DATABASE_URL", database_url(pool).await)
        .env("SECRET_KEY", "test-secret")
        .env("ENCRYPTION_KEY", "test-key")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + PATIENCE;
    let claimed: Option<String> = loop {
        let (status, by): (String, Option<String>) =
            sqlx::query_as("SELECT status, leased_by FROM stage_runs WHERE id = $1")
                .bind(run)
                .fetch_one(pool)
                .await
                .unwrap();
        if status != "queued" {
            break by;
        }
        if Instant::now() > deadline {
            let _ = worker.kill();
            panic!("the worker did not claim run {run}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let killed = Command::new("kill")
        .args(["-TERM", &worker.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let ended = tokio::task::spawn_blocking(move || worker.wait())
        .await
        .unwrap()
        .unwrap();

    assert!(ended.success(), "{ended}");
    assert_eq!(claimed.as_deref(), Some("runner-builder"));
}

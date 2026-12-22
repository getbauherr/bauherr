#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use bauherr_server::clock::Clock;
use common::{NewRecord, TestApp, World};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test]
async fn a_seeded_record_is_in_the_database_and_the_app_answers(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = World::seed(&app.pool, "alpha").await;
    let record = common::record(
        &app.pool,
        &world,
        app.clock.now(),
        NewRecord {
            number: 1000,
            stage: "brief",
            waiting_on: "owner",
            data: json!({ "title": "Export fails on empty lists" }),
            events: &[
                ("record.created", "factory", json!({})),
                ("intake.accepted", "agent", json!({ "type": "bug" })),
            ],
        },
    )
    .await;

    let stored: (String, String, i64) = sqlx::query_as(
        "SELECT r.stage, r.source_repo, (SELECT count(*) FROM events e WHERE e.record_id = r.id)
         FROM records r WHERE r.id = $1 AND r.workspace_id = $2",
    )
    .bind(record)
    .bind(world.workspace)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(stored, ("brief".to_owned(), common::REPO.to_owned(), 2));

    let health = app.get("/api/health").await;
    assert_eq!(health.status, StatusCode::OK);
    assert_eq!(health.json()["startedAt"], "2026-11-19T10:00:00.000Z");
}

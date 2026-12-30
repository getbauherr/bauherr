#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod views_support;

use common::{TestApp, World};
use serde_json::{Value, json};
use sqlx::PgPool;
use views_support::{Spec, record};

async fn card(app: &TestApp, world: &World, number: i32, stage: &'static str) -> i64 {
    record(&app.pool, world, Spec::new(number, stage, "agents")).await
}

async fn order(app: &TestApp, stage: &str) -> Vec<i64> {
    sqlx::query_scalar("SELECT id FROM records WHERE stage = $1 ORDER BY rank")
        .bind(stage)
        .fetch_all(&app.pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_card_is_moved_within_its_stage_only(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = World::seed(&app.pool, "alpha").await;
    let beta = World::seed(&app.pool, "beta").await;
    let cookie = app.session(world.account).await;
    let [a, b, c] = [
        card(&app, &world, 1, "build").await,
        card(&app, &world, 2, "build").await,
        card(&app, &world, 3, "build").await,
    ];
    let verifying = card(&app, &world, 4, "verify").await;
    let foreign = card(&app, &beta, 5, "build").await;
    let move_card = async |record: i64, after: Value| {
        let body = json!({ "recordId": record, "afterId": after });
        let reply = app.post_as(&cookie, "/api/board/move", &body).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()["moved"].as_bool().unwrap()
    };

    assert!(move_card(c, Value::Null).await);
    assert!(move_card(b, json!(c)).await);
    assert_eq!(
        order(&app, "build")
            .await
            .iter()
            .filter(|id| **id != foreign)
            .copied()
            .collect::<Vec<_>>(),
        [c, b, a]
    );
    for (record, after) in [
        (a, json!(verifying)),
        (a, json!(foreign)),
        (foreign, Value::Null),
        (999, Value::Null),
    ] {
        assert!(!move_card(record, after.clone()).await, "{record} {after}");
    }

    for body in [
        json!({ "recordId": a }),
        json!({ "recordId": 0, "afterId": null }),
        json!({ "recordId": a, "afterId": -1 }),
    ] {
        let reply = app.post_as(&cookie, "/api/board/move", &body).await;
        assert_eq!(reply.status, 404, "{body}");
    }
}

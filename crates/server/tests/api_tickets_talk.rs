#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod api_tickets_support;
mod common;
mod engine_support;
mod refine_support;
mod writer_support;

use api_tickets_support::Web;
use bauherr_server::state::LlmError;
use refine_support::reply;
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test]
async fn an_answer_runs_a_turn_and_a_failed_one_can_be_retried(pool: PgPool) {
    let web = Web::new(pool).await;
    let id = web.bed.brief().await;
    web.bed
        .llm()
        .fail(LlmError::ModelUnavailable("down".to_owned()));
    let answer = json!({ "decisionId": "d1", "option": "b" });
    assert_eq!(
        web.ok(id, "refine/answer", answer).await,
        json!({ "failed": true })
    );
    let retry = json!({ "failedId": web.bed.view(id).await.failed[0].id });
    web.bed.llm().answer(reply(&json!({ "status": "done" })));
    web.done(id, "refine/retry", retry.clone()).await;
    web.refused(
        id,
        "refine/retry",
        retry,
        "That refinement already went through: reload the page.",
    )
    .await;
    web.missing(id, "refine/answer", json!({ "option": "b" }))
        .await;
    web.missing(
        id,
        "refine/pin",
        json!({ "attachment": 1, "x": 101, "y": 1, "text": "t" }),
    )
    .await;
    web.missing(id, "refine/retry", json!([1])).await;
}

#[sqlx::test]
async fn relations_are_added_refused_and_removed(pool: PgPool) {
    let web = Web::new(pool).await;
    let first = web.bed.rig.record().await;
    let second = web.bed.rig.record().await;
    let bench = &web.bed.rig.bench;
    bench.issues(&["no ticket"]).await;
    bench.sync().await;
    let numbers: Vec<i32> =
        sqlx::query_scalar("SELECT source_number FROM records WHERE id IN ($1, $2) ORDER BY id")
            .bind(first)
            .bind(second)
            .fetch_all(web.bed.pool())
            .await
            .unwrap();
    let mine = bench.item(numbers[0].into()).await;
    let other = bench.item(numbers[1].into()).await;
    let loose = bench.item(i64::from(numbers[1]) + 1).await;

    let blocks = json!({ "group": "blocks", "other": other });
    web.done(first, "relations", blocks.clone()).await;
    assert_eq!(bench.edges().await, [(mine, other, "blocks".to_owned())]);

    let looped = web
        .ok(
            first,
            "relations",
            json!({ "group": "blocked-by", "other": other }),
        )
        .await;
    assert!(looped["error"].is_string(), "{looped}");
    web.refused(
        first,
        "relations",
        json!({ "group": "blocks", "other": loose }),
        "That ticket is not on the board, so the link cannot be written to the forge.",
    )
    .await;
    web.done(first, "relations/remove", blocks.clone()).await;
    assert!(bench.edges().await.is_empty());

    bench.set_product_state("observing").await;
    web.refused(
        first,
        "relations",
        blocks,
        "Product p is observing: nothing is written to the forge.",
    )
    .await;
    web.missing(
        first,
        "relations",
        json!({ "group": "beside", "other": other }),
    )
    .await;
    web.missing(first, "relations", json!({ "group": "blocks", "other": 0 }))
        .await;
}

#[sqlx::test]
async fn the_owner_steers_and_undoes(pool: PgPool) {
    let web = Web::new(pool).await;
    let id = web.bed.brief().await;
    web.bed
        .llm()
        .answer(json!({ "say": "It is open.", "tool": "answer" }).to_string());
    assert_eq!(
        web.ok(id, "steer", json!({ "text": "what now?" })).await,
        json!({ "outcome": { "kind": "answer" } })
    );
    web.missing(id, "steer", json!({ "text": " " })).await;
    let undone = web.on(id, "steer/undone", json!({})).await;
    assert_eq!(
        (undone.status.as_u16(), undone.text()),
        (204, String::new())
    );
}

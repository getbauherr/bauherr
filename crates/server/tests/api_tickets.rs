#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod api_tickets_support;
mod common;
mod engine_support;
mod refine_support;
mod writer_support;

use api_tickets_support::Web;
use bauherr_forge::ForgeRead;
use common::REPO;
use serde_json::json;
use sqlx::PgPool;

const STALE: &str = "The ticket moved while this was open. Reload to see where it is now.";

#[sqlx::test]
async fn a_decision_is_taken_and_a_stale_or_unfit_one_is_not(pool: PgPool) {
    let web = Web::new(pool).await;
    let id = web.bed.brief().await;
    let seq = web.bed.rig.seq(id).await;
    let decision = json!({ "ask": "brief", "choice": "request-changes", "seq": seq });

    let old = json!({ "ask": "brief", "choice": "request-changes", "seq": seq + 1, "note": "No" });
    web.refused(id, "decide", old, STALE).await;
    web.refused(
        id,
        "decide",
        decision.clone(),
        "The note of request-changes must have 1 to 1000 characters: fix it.",
    )
    .await;

    for unfit in [
        json!({ "choice": "approve", "seq": seq }),
        json!({ "ask": "", "choice": "approve", "seq": seq }),
        json!({ "ask": "brief", "choice": "approve", "seq": -1 }),
        json!({ "ask": "brief", "choice": "approve", "seq": seq, "criteria": [""] }),
    ] {
        web.missing(id, "decide", unfit).await;
    }
    web.missing(999_999, "decide", decision.clone()).await;

    let mut noted = decision;
    noted["note"] = json!("Narrow it");
    web.done(id, "decide", noted.clone()).await;
    web.refused(id, "decide", noted, STALE).await;
}

#[sqlx::test]
async fn a_ticket_is_archived_discarded_and_restored(pool: PgPool) {
    let web = Web::new(pool).await;
    let id = web.bed.rig.fresh().await;
    web.refused(
        id,
        "restore",
        json!({}),
        "Only an archived or forge-closed ticket can be restored: reload the page.",
    )
    .await;
    for reason in ["  ".to_owned(), "x".repeat(1001)] {
        web.missing(id, "archive", json!({ "reason": reason }))
            .await;
    }
    web.done(id, "archive", json!({ "reason": " later " }))
        .await;
    web.refused(
        id,
        "discard",
        json!({}),
        "Only a ticket before Ship that is still open can be discarded: reload the page.",
    )
    .await;
    web.done(id, "restore", json!({})).await;
    web.done(id, "discard", json!({})).await;
}

#[sqlx::test]
async fn a_run_is_stopped_and_without_one_there_is_nothing_to_restart(pool: PgPool) {
    let web = Web::new(pool).await;
    let id = web.bed.rig.fresh().await;
    web.done(id, "run/restart", json!({})).await;
    web.done(id, "run/stop", json!({})).await;
    for verb in ["stop", "restart"] {
        let sentence = format!("Record {id} has no run to {verb}: reload the page.");
        web.refused(id, &format!("run/{verb}"), json!({}), &sentence)
            .await;
    }
}

#[sqlx::test]
async fn words_to_the_running_agent_become_a_comment_on_the_issue(pool: PgPool) {
    let web = Web::new(pool).await;
    let id = web.bed.rig.fresh().await;
    let forge = web.bed.rig.bench.app.forge.clone();
    let number = forge.issues(REPO)[0].number;
    let before = forge
        .list_issue_comments(REPO, number, None)
        .await
        .unwrap()
        .len();
    for text in ["   ".to_owned(), "x".repeat(10_001)] {
        web.missing(id, "run/steer", json!({ "text": text })).await;
    }
    web.done(id, "run/steer", json!({ "text": " Use the cache " }))
        .await;
    let comments = forge.list_issue_comments(REPO, number, None).await.unwrap();
    assert_eq!(comments.len(), before + 1);
    assert!(comments.last().unwrap().body.contains("Use the cache"));
}

#[sqlx::test]
async fn a_ticket_of_another_workspace_is_missing_on_every_action(pool: PgPool) {
    let web = Web::new(pool).await;
    let id = web.bed.rig.fresh().await;
    let other = common::workspace(web.bed.pool(), "zulu").await;
    sqlx::query("UPDATE records SET workspace_id = $2 WHERE id = $1")
        .bind(id)
        .bind(other)
        .execute(web.bed.pool())
        .await
        .unwrap();
    for (action, body) in [
        (
            "decide",
            json!({ "ask": "brief", "choice": "approve", "seq": 0 }),
        ),
        ("archive", json!({})),
        ("discard", json!({})),
        ("restore", json!({})),
        ("run/steer", json!({ "text": "hi" })),
        ("run/stop", json!({})),
        ("run/restart", json!({})),
        (
            "refine/answer",
            json!({ "decisionId": "d1", "option": "a" }),
        ),
        (
            "refine/pin",
            json!({ "attachment": 1, "x": 1, "y": 1, "text": "t" }),
        ),
        ("refine/retry", json!({ "failedId": 1 })),
        ("relations", json!({ "group": "blocks", "other": 1 })),
        ("relations/remove", json!({ "group": "blocks", "other": 1 })),
        ("steer", json!({ "text": "hi" })),
        ("steer/undone", json!({})),
    ] {
        web.missing(id, action, body).await;
    }
}

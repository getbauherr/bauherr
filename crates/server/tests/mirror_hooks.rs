#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use std::fmt::Write;

use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use bauherr_forge::ForgeWrite;
use bauherr_server::mirror::hooks::{receive, run_item_job};
use bauherr_server::secrets::encrypt;
use common::{NOW, REPO, at, connection, event, ticket_source};
use hmac::{Hmac, KeyInit, Mac};
use mirror_support::Mirror;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;

const SECRET: &str = "test-hook-secret";

fn sign(body: &str, secret: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    let mut signature = String::from("sha256=");
    for byte in mac.finalize().into_bytes() {
        write!(signature, "{byte:02x}").unwrap();
    }
    signature
}

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let pair = |(name, value): &(&'static str, &str)| {
        let value = HeaderValue::from_str(value).unwrap();
        (HeaderName::from_static(name), value)
    };
    pairs.iter().map(pair).collect()
}

async fn hooked(pool: PgPool) -> Mirror {
    let m = Mirror::new(pool).await;
    set_secret(&m, m.world.connection, SECRET).await;
    m
}

async fn set_secret(m: &Mirror, connection: i64, secret: &str) {
    sqlx::query("UPDATE connections SET webhook_secret = $2 WHERE id = $1")
        .bind(connection)
        .bind(encrypt(&m.app.state.keys, secret).unwrap())
        .execute(&m.app.pool)
        .await
        .unwrap();
}

async fn deliver_to(m: &Mirror, connection: i64, headers: &HeaderMap, body: &str) -> StatusCode {
    let keys = &m.app.state.keys;
    receive(
        &m.app.pool,
        keys,
        connection,
        headers,
        body.as_bytes(),
        at(NOW),
    )
    .await
    .unwrap()
}

/// A GitHub delivery of `event`, signed with the secret of the Connection.
async fn deliver(m: &Mirror, event: &str, body: &Value) -> StatusCode {
    let body = body.to_string();
    let signed = headers(&[
        ("x-github-event", event),
        ("x-hub-signature-256", &sign(&body, SECRET)),
    ]);
    deliver_to(m, m.world.connection, &signed, &body).await
}

fn about(repo: &str, number: i64) -> Value {
    json!({ "repository": { "full_name": repo }, "issue": { "number": number } })
}

async fn queued(m: &Mirror) -> Vec<Value> {
    m.rows("SELECT payload FROM jobs WHERE kind = 'mirror-item' AND status = 'queued' ORDER BY id")
        .await
}

async fn delivered_at(m: &Mirror) -> Value {
    m.rows("SELECT coalesce(to_jsonb(webhook_delivered_at), 'null') FROM connections ORDER BY id")
        .await
        .remove(0)
}

#[sqlx::test]
async fn a_delivery_without_the_secret_of_its_connection_is_refused(pool: PgPool) {
    let m = hooked(pool).await;
    let plain = connection(&m.app.pool, m.world.workspace, "github").await;
    let empty = connection(&m.app.pool, m.world.workspace, "github").await;
    set_secret(&m, empty, "").await;
    let empty_token = connection(&m.app.pool, m.world.workspace, "gitlab").await;
    set_secret(&m, empty_token, "").await;
    let body = about(REPO, 3).to_string();
    let signed_by = |secret: &str| {
        headers(&[
            ("x-github-event", "issues"),
            ("x-hub-signature-256", &sign(&body, secret)),
        ])
    };
    let own = m.world.connection;
    let cases = [
        (own, signed_by("another-secret"), "a wrong signature"),
        (
            own,
            headers(&[("x-github-event", "issues")]),
            "no signature",
        ),
        (
            own,
            headers(&[("x-gitlab-token", SECRET)]),
            "the token of the other forge",
        ),
        (99_999, signed_by(SECRET), "an unknown Connection"),
        (plain, signed_by(""), "a Connection without a secret"),
        (
            plain,
            signed_by("undefined"),
            "a Connection without a secret",
        ),
        (empty, signed_by(""), "an empty secret"),
        (
            empty_token,
            headers(&[("x-gitlab-token", "")]),
            "an empty token",
        ),
    ];

    for (connection, headers, case) in cases {
        let status = deliver_to(&m, connection, &headers, &body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{case}");
    }
    assert_eq!(delivered_at(&m).await, Value::Null);
    assert_eq!(queued(&m).await, [0; 0]);
}

#[sqlx::test]
async fn a_verified_delivery_of_an_untracked_repository_is_noted_and_queues_nothing(pool: PgPool) {
    let m = hooked(pool).await;

    let status = deliver(&m, "issues", &about("nobody/else", 3)).await;

    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(queued(&m).await, [0; 0]);
    assert_eq!(delivered_at(&m).await, json!("2026-11-19T10:00:00+00:00"));
    assert_eq!(
        deliver(&m, "issues", &json!("not an event")).await,
        StatusCode::ACCEPTED
    );
}

#[sqlx::test]
async fn each_item_of_a_tracked_repository_gets_one_queued_job(pool: PgPool) {
    let m = hooked(pool).await;
    let job = |number: i64| json!({ "source": m.world.source, "kind": "issue", "number": number });

    assert_eq!(
        deliver(&m, "issue_comment", &about("ACME/App", 3)).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(queued(&m).await, [job(3)]);

    deliver(&m, "issues", &about(REPO, 3)).await;
    assert_eq!(queued(&m).await, [job(3)], "the same item again");

    deliver(&m, "issues", &about(REPO, 4)).await;
    assert_eq!(queued(&m).await, [job(3), job(4)]);
}

#[sqlx::test]
async fn a_delivery_for_an_archived_workspace_queues_nothing(pool: PgPool) {
    let m = hooked(pool).await;
    sqlx::query("UPDATE workspaces SET archived_at = now()")
        .execute(&m.app.pool)
        .await
        .unwrap();

    assert_eq!(
        deliver(&m, "issues", &about(REPO, 3)).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(queued(&m).await, [0; 0]);
    let payload = json!({ "source": m.world.source, "kind": "issue", "number": 3 });
    assert_eq!(run_item_job(&m.deps(), &payload).await.unwrap(), 0);
}

#[sqlx::test]
async fn a_status_queues_the_open_pull_requests_with_that_head_commit(pool: PgPool) {
    let m = hooked(pool).await;
    let (pull, sha) = m.pull("fix", "").await;
    m.pull("other", "").await;
    m.settle().await;
    let status = |sha: &str| json!({ "repository": { "full_name": REPO }, "sha": sha });

    assert_eq!(
        deliver(&m, "status", &status("unknown")).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(queued(&m).await, [0; 0]);

    deliver(&m, "status", &status(&sha)).await;
    let job = json!({ "source": m.world.source, "kind": "pr", "number": pull.number });
    assert_eq!(queued(&m).await, [job]);
}

#[sqlx::test]
async fn a_gitlab_delivery_is_verified_by_its_token(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let w = m.world;
    let gitlab = connection(&m.app.pool, w.workspace, "gitlab").await;
    let source = ticket_source(&m.app.pool, w.workspace, w.product, gitlab, "group/web").await;
    set_secret(&m, gitlab, SECRET).await;
    let body = json!({
        "project": { "path_with_namespace": "group/web" }, "object_attributes": { "iid": 7 },
    })
    .to_string();
    let with_token = |token: &str| {
        headers(&[
            ("x-gitlab-event", "Merge Request Hook"),
            ("x-gitlab-token", token),
        ])
    };

    let refused = deliver_to(&m, gitlab, &with_token("wrong"), &body).await;
    let accepted = deliver_to(&m, gitlab, &with_token(SECRET), &body).await;

    assert_eq!(
        (refused, accepted),
        (StatusCode::UNAUTHORIZED, StatusCode::ACCEPTED)
    );
    assert_eq!(
        queued(&m).await,
        [json!({ "source": source, "kind": "pr", "number": 7 })]
    );
}

#[sqlx::test]
async fn a_delivery_brings_the_reporters_reply_and_the_ticket_reacts_without_a_sync(pool: PgPool) {
    let m = hooked(pool).await;
    let issue = m.issue("broken").await.number;
    m.settle().await;
    let record = m.ticket(issue).await;
    let asked = at("2025-12-01T00:00:00Z");
    let question = json!({ "kind": "question", "target": { "repo": REPO, "number": issue } });
    for (kind, data) in [
        ("intake.asked", json!({ "round": 1 })),
        ("forge.write.done", question),
    ] {
        event(
            &m.app.pool,
            m.world.workspace,
            record,
            asked,
            kind,
            "factory",
            &data,
        )
        .await;
    }
    m.forge().acting_as("jo");
    m.forge()
        .comment_on_issue(REPO, issue, "the answer is yes")
        .await
        .unwrap();

    deliver(&m, "issue_comment", &about(REPO, issue)).await;
    let job = queued(&m).await.remove(0);
    let stored = run_item_job(&m.deps(), &job).await.unwrap();

    assert_eq!(stored, 1);
    assert_eq!(
        m.event_types(record).await,
        ["intake.asked", "forge.write.done", "reporter.replied"]
    );
    let actor: String =
        sqlx::query_scalar("SELECT actor FROM events WHERE type = 'reporter.replied'")
            .fetch_one(&m.app.pool)
            .await
            .unwrap();
    assert_eq!(actor, "reporter");
    assert_eq!(*m.neighbours.engine.advanced.lock().unwrap(), [record]);

    run_item_job(&m.deps(), &job).await.unwrap();
    assert_eq!(
        m.event_types(record).await.len(),
        3,
        "the reply counts once"
    );
}

#[sqlx::test]
async fn an_item_job_with_a_payload_of_another_shape_fails(pool: PgPool) {
    let m = Mirror::new(pool).await;
    let payload = json!({ "source": m.world.source, "kind": "commit", "number": 1 });

    assert!(run_item_job(&m.deps(), &payload).await.is_err());
}

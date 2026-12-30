#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod mcp_support;
mod writer_support;

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE};
use axum::http::{Method, Request};
use bauherr_server::mcp::MAX_BODY_BYTES;
use bauherr_server::runs::tools::{AGENT_INSTRUCTIONS, IDLE_PAUSE_MINUTES};
use chrono::TimeDelta;
use common::{TestApp, World, account, membership, workspace};
use mcp_support::{ACCEPTS, agent_key, call, personal_key, post, rpc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

const UNAUTHORIZED: &str =
    r#"{"jsonrpc":"2.0","error":{"code":-32001,"message":"unauthorized"},"id":null}"#;

#[derive(Deserialize)]
struct Exchange {
    label: String,
    key: String,
    headers: BTreeMap<String, String>,
    body: String,
    status: u16,
    answer: String,
}

async fn seeded(pool: PgPool) -> (TestApp, World, String, String) {
    let app = TestApp::new(pool);
    let world = World::seed(&app.pool, "alpha").await;
    let agent = agent_key(&app, world.account, world.workspace).await;
    let person = personal_key(&app, world.account).await;
    (app, world, agent, person)
}

async fn status_with(app: &TestApp, authorization: Option<&str>) -> (u16, String, Option<String>) {
    let mut request = Request::post("/mcp")
        .header(ACCEPT, ACCEPTS)
        .header(CONTENT_TYPE, "application/json");
    if let Some(authorization) = authorization {
        request = request.header(AUTHORIZATION, authorization);
    }
    let body = Body::from(rpc("ping", &json!({})));
    let reply = app.send(request.body(body).unwrap()).await;
    let challenge = reply.headers.get(WWW_AUTHENTICATE);
    (
        reply.status.as_u16(),
        reply.text(),
        challenge.map(|value| value.to_str().unwrap().to_owned()),
    )
}

async fn status_of(app: &TestApp, key: &str) -> u16 {
    status_with(app, Some(&format!("Bearer {key}"))).await.0
}

#[test]
fn the_instructions_name_the_pause_of_an_idle_agent() {
    assert!(AGENT_INSTRUCTIONS.contains(&format!("On idle: wait {IDLE_PAUSE_MINUTES} minute(s)")));
}

/// `tests/mcp/wire.json` holds what the TypeScript route answered through the MCP SDK, recorded with bun.
#[sqlx::test]
async fn the_endpoint_answers_byte_for_byte_what_the_typescript_route_answered(pool: PgPool) {
    let (app, _, agent, person) = seeded(pool).await;
    let cases: Vec<Exchange> = serde_json::from_str(include_str!("mcp/wire.json")).unwrap();
    assert_eq!(cases.len(), 106);

    for case in cases {
        let key = if case.key == "agent" { &agent } else { &person };
        let mut request = Request::post("/mcp").header(AUTHORIZATION, format!("Bearer {key}"));
        for (name, value) in &case.headers {
            request = request.header(name, value);
        }
        let reply = app.send(request.body(Body::from(case.body)).unwrap()).await;

        assert_eq!(reply.status.as_u16(), case.status, "{}", case.label);
        assert_eq!(reply.text(), case.answer, "{}", case.label);
        let content_type = reply.headers.get(CONTENT_TYPE).map(|v| v.to_str().unwrap());
        let expected = (!case.answer.is_empty()).then_some("application/json");
        assert_eq!(content_type, expected, "{}", case.label);
    }
}

#[sqlx::test]
async fn a_request_without_a_key_that_resolves_is_refused_with_a_bearer_challenge(pool: PgPool) {
    let (app, world, agent, person) = seeded(pool).await;
    let revoked = agent_key(&app, world.account, world.workspace).await;
    sqlx::query(
        "UPDATE agent_keys SET revoked_at = now() WHERE id = (SELECT max(id) FROM agent_keys)",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let refusal = (401, UNAUTHORIZED.to_owned(), Some("Bearer".to_owned()));

    for authorization in [
        None,
        Some("Bearer".to_owned()),
        Some("Bearer ".to_owned()),
        Some(format!("Basic {agent}")),
        Some(format!("Bearer{agent}")),
        Some("Bearer bha_unknown".to_owned()),
        Some(format!("Bearer {revoked}")),
    ] {
        let answer = status_with(&app, authorization.as_deref()).await;
        assert_eq!(answer, refusal, "{authorization:?}");
    }
    for authorization in [
        format!("Bearer {agent}"),
        format!("bearer   {agent}"),
        format!("BEARER {person}"),
    ] {
        let answer = status_with(&app, Some(&authorization)).await;
        assert_eq!(answer.0, 200, "{authorization}");
    }
}

#[sqlx::test]
async fn a_key_dies_with_the_right_of_its_owner_to_work_in_the_workspace(pool: PgPool) {
    let (app, world, agent, person) = seeded(pool).await;
    let set = async |sql: &'static str| {
        sqlx::query(sql)
            .bind(world.workspace)
            .bind(world.account)
            .execute(&app.pool)
            .await
            .unwrap();
    };
    assert_eq!(status_of(&app, &agent).await, 200);

    set("UPDATE workspaces SET archived_at = now() WHERE id = $1 AND $2 > 0").await;
    assert_eq!(status_of(&app, &agent).await, 401);
    assert_eq!(status_of(&app, &person).await, 200);
    set("UPDATE workspaces SET archived_at = NULL WHERE id = $1 AND $2 > 0").await;
    assert_eq!(status_of(&app, &agent).await, 200);

    set("UPDATE accounts SET lock_until = now() + interval '1 hour' WHERE id = $2 AND $1 > 0")
        .await;
    assert_eq!(status_of(&app, &agent).await, 401);
    assert_eq!(status_of(&app, &person).await, 401);
    app.clock.advance(TimeDelta::days(400));
    assert_eq!(status_of(&app, &agent).await, 200);
    assert_eq!(status_of(&app, &person).await, 200);

    set("UPDATE accounts SET role = 'product-owner', api_key_hash = NULL WHERE id = $2 AND $1 > 0")
        .await;
    assert_eq!(status_of(&app, &agent).await, 401);
}

#[sqlx::test]
async fn a_bauherr_who_left_the_workspace_loses_the_key_and_an_admin_needs_no_membership(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = World::seed(&app.pool, "alpha").await;
    let bauherr = account(&app.pool, "bo@example.com", "bauherr").await;
    membership(&app.pool, bauherr, world.workspace, "workspace").await;
    let (of_admin, of_bauherr) = (
        agent_key(&app, world.account, world.workspace).await,
        agent_key(&app, bauherr, world.workspace).await,
    );
    assert_eq!(status_of(&app, &of_bauherr).await, 200);

    sqlx::query("DELETE FROM memberships")
        .execute(&app.pool)
        .await
        .unwrap();

    assert_eq!(status_of(&app, &of_bauherr).await, 401);
    assert_eq!(status_of(&app, &of_admin).await, 200);
}

#[sqlx::test]
async fn a_key_acts_in_its_own_workspace_even_when_its_owner_works_in_several(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = World::seed(&app.pool, "alpha").await;
    let beta = workspace(&app.pool, "beta").await;
    membership(&app.pool, world.account, beta, "workspace").await;
    let key = agent_key(&app, world.account, beta).await;

    let connect = json!({ "role": "builder", "clientSession": "test-session-1" });
    let session = call(&app, &key, "connect", connect).await.unwrap();

    let home: i64 =
        sqlx::query_scalar("SELECT workspace_id FROM agent_sessions WHERE public_id = $1")
            .bind(session["session"].as_str().unwrap())
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(home, beta);
}

#[sqlx::test]
async fn only_post_is_allowed_and_the_others_need_no_key(pool: PgPool) {
    let app = TestApp::new(pool);

    for method in [Method::GET, Method::DELETE, Method::PUT] {
        let request = Request::builder().method(&method).uri("/mcp");
        let reply = app.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(
            (reply.status.as_u16(), reply.text()),
            (405, String::new()),
            "{method}"
        );
    }
}

#[sqlx::test]
async fn a_request_the_sdk_schema_refused_is_an_internal_error_of_the_call(pool: PgPool) {
    let (app, _, agent, _) = seeded(pool).await;

    for (method, params) in [
        ("initialize", json!({ "protocolVersion": "2025-06-18" })),
        (
            "initialize",
            json!({ "protocolVersion": 1, "capabilities": {}, "clientInfo": {} }),
        ),
        ("tools/call", json!({})),
        ("tools/call", json!({ "name": 5 })),
        ("tools/call", json!({ "name": "connect", "arguments": [] })),
        (
            "tools/call",
            json!({ "name": "connect", "arguments": null }),
        ),
    ] {
        let reply = app.send(post(&agent, rpc(method, &params))).await;
        let answer: Value = reply.json();
        assert_eq!(reply.status, 200, "{method} {params}");
        assert_eq!(answer["error"]["code"], -32603, "{method} {params}");
        assert_eq!(answer["id"], 1);
    }
}

#[sqlx::test]
async fn a_body_over_four_mebibytes_is_refused(pool: PgPool) {
    let (app, _, agent, _) = seeded(pool).await;
    let body = format!("\"{}\"", "x".repeat(MAX_BODY_BYTES));

    let reply = app.send(post(&agent, body)).await;

    assert_eq!(reply.status, 413);
    assert_eq!(
        reply.text(),
        r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Payload Too Large: Request body must not exceed 4194304 bytes"},"id":null}"#
    );
}

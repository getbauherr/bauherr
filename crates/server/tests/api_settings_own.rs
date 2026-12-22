#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use api_settings_support::{Desk, assert_error, assert_field, assert_saved, state_of};
use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test]
async fn the_forge_login_is_saved_without_the_at_sign_and_cleared_when_empty(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let login = || async {
        sqlx::query_scalar::<_, Option<String>>("SELECT github_login FROM accounts WHERE id = $1")
            .bind(desk.bauherr)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let path = "/api/settings/profile/login";
    assert_saved(&desk.bauherr(path, json!({"githubLogin": "  @octo "})).await);
    assert_eq!(login().await.as_deref(), Some("octo"));
    assert_saved(&desk.bauherr(path, json!({"githubLogin": ""})).await);
    assert_eq!(login().await, None);
}

#[sqlx::test]
async fn a_forge_login_of_another_account_is_refused_on_its_field(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let path = "/api/settings/profile/login";
    assert_saved(&desk.admin(path, json!({"githubLogin": "octo"})).await);
    let second = desk.bauherr(path, json!({"githubLogin": "@Octo"})).await;
    assert_field(
        &second,
        "githubLogin",
        "This forge login is already linked to another account",
    );
}

#[sqlx::test]
async fn a_minted_key_is_shown_once_and_a_label_defaults_to_agent(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let state = desk
        .bauherr("/api/settings/agent-keys", json!({"label": " laptop "}))
        .await;
    let key = state["notice"].as_str().unwrap();
    assert!(key.starts_with("bha_") && key.len() == 68, "{key}");
    assert_eq!(state["saved"], true);
    desk.bauherr("/api/settings/agent-keys", json!({})).await;
    let labels: Vec<String> =
        sqlx::query_scalar("SELECT label FROM agent_keys WHERE owner_id = $1 ORDER BY id")
            .bind(desk.bauherr)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(labels, ["laptop", "agent"]);
    let listed = desk
        .app
        .get_as(&desk.bauherr_cookie, "/api/settings/api-key")
        .await
        .text();
    assert!(!listed.contains(key));
}

#[sqlx::test]
async fn a_key_needs_a_workspace_the_caller_belongs_to(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let (_, cookie) = desk.app.signed_in("loner@example.com", "bauherr").await;
    let reply = desk
        .app
        .post_as(&cookie, "/api/settings/agent-keys", &json!({}))
        .await;
    assert_error(&state_of(&reply), "No Workspace selected.");
}

#[sqlx::test]
async fn only_the_owner_revokes_a_key_and_a_bad_id_is_no_resource(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    desk.admin("/api/settings/agent-keys", json!({})).await;
    let key: i64 = sqlx::query_scalar("SELECT id FROM agent_keys WHERE owner_id = $1")
        .bind(desk.admin)
        .fetch_one(&pool)
        .await
        .unwrap();
    let path = format!("/api/settings/agent-keys/{key}/revoke");
    assert_error(&desk.bauherr(&path, json!({})).await, "No such agent key.");
    assert_saved(&desk.admin(&path, json!({})).await);
    let revoked: bool =
        sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM agent_keys WHERE id = $1")
            .bind(key)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(revoked);
    let missing = desk
        .app
        .post_as(
            &desk.admin_cookie,
            "/api/settings/agent-keys/abc/revoke",
            &json!({}),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.text(), "");
}

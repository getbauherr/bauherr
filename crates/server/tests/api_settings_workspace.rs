#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use api_settings_support::{Desk, assert_error, assert_field, assert_saved};
use common::workspace;
use serde_json::json;
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[sqlx::test]
async fn the_workspace_is_renamed_and_a_blank_name_needs_attention(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let path = "/api/settings/workspace/general";
    assert_saved(&desk.admin(path, json!({"name": "  Acme GmbH "})).await);
    let name: String = sqlx::query_scalar("SELECT name FROM workspaces WHERE id = $1")
        .bind(desk.workspace)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "Acme GmbH");
    assert_field(
        &desk.admin(path, json!({"name": "   "})).await,
        "name",
        "This field is required.",
    );
}

#[sqlx::test]
async fn models_and_budget_are_saved_and_a_budget_error_lands_on_the_amount_field(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let path = "/api/settings/workspace/models";
    let saved = desk
        .admin(
            path,
            json!({"budgetUnit": "usd", "budgetAmount": " 12.5 ", "tier_cheap": "small"}),
        )
        .await;
    assert_saved(&saved);
    let (unit, micro, tiers): (String, Option<i64>, serde_json::Value) = sqlx::query_as(
        "SELECT budget_unit, budget_micro_usd_30d, model_by_tier FROM workspaces WHERE id = $1",
    )
    .bind(desk.workspace)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((unit.as_str(), micro), ("usd", Some(12_500_000)));
    assert_eq!(tiers["cheap"], "small");
    assert!(tiers["standard"].is_string() && tiers["strong"].is_string());

    for (unit, amount, sentence) in [
        ("usd", "-1", "-1 is less than the min allowed Value of 0."),
        ("tokens", "lots", "Please enter a valid number."),
    ] {
        let refused = desk
            .admin(path, json!({"budgetUnit": unit, "budgetAmount": amount}))
            .await;
        assert_field(&refused, "budgetAmount", sentence);
    }
    let tokens = desk
        .admin(path, json!({"budgetUnit": "tokens", "budgetAmount": ""}))
        .await;
    assert_saved(&tokens);
}

#[sqlx::test]
async fn the_gateway_key_cannot_rotate_while_the_gateway_is_off(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let state = desk
        .admin("/api/settings/workspace/key/rotate", json!({}))
        .await;
    assert_error(
        &state,
        "gateway management is off: GATEWAY_ADMIN_URL is not set",
    );
}

#[sqlx::test]
async fn prices_report_that_refreshing_is_switched_off(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let state = desk.admin("/api/settings/prices/refresh", json!({})).await;
    assert_error(
        &state,
        "Price updates are switched off on this instance (BAUHERR_PRICES_REFRESH=0).",
    );
}

#[sqlx::test]
async fn deleting_needs_the_typed_name_and_another_workspace(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let path = "/api/settings/workspace/delete";
    for (typed, sentence) in [
        ("", "Type the Workspace name to confirm."),
        ("Acme", "Type the Workspace name to confirm."),
        ("acme", "You cannot delete your last Workspace."),
    ] {
        assert_error(&desk.admin(path, json!({"confirm": typed})).await, sentence);
    }
    workspace(&pool, "beta").await;
    assert_saved(&desk.admin(path, json!({"confirm": " acme "})).await);
    let archived: bool =
        sqlx::query_scalar("SELECT archived_at IS NOT NULL FROM workspaces WHERE id = $1")
            .bind(desk.workspace)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(archived);
    let audit: Vec<(String, String)> = sqlx::query_as("SELECT kind, actor FROM human_touches")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        audit,
        [(
            "workspace:delete".to_owned(),
            "admin@example.com".to_owned()
        )]
    );
}

#[sqlx::test]
async fn an_archived_workspace_comes_back_and_a_live_one_does_not(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let beta = workspace(&pool, "beta").await;
    assert_saved(
        &desk
            .admin("/api/settings/workspace/delete", json!({"confirm": "acme"}))
            .await,
    );
    let live = format!("/api/settings/workspaces/{beta}/restore");
    assert_error(
        &desk.admin(&live, json!({})).await,
        "This Workspace cannot be restored.",
    );
    let path = format!("/api/settings/workspaces/{}/restore", desk.workspace);
    assert_saved(&desk.admin(&path, json!({})).await);
    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM human_touches ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(kinds, ["workspace:delete", "workspace:restore"]);
}

#[sqlx::test]
async fn a_created_workspace_joins_the_admin_and_refuses_a_name_or_slug_taken(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let path = "/api/settings/workspaces";
    assert_error(
        &desk.admin(path, json!({"name": "  "})).await,
        "Name is required.",
    );
    assert_field(
        &desk.admin(path, json!({"name": "!!!"})).await,
        "slug",
        "Use letters or digits",
    );
    assert_saved(&desk.admin(path, json!({"name": " Beta Site "})).await);
    let members: Vec<i64> = sqlx::query_scalar(
        "SELECT m.account_id FROM memberships m JOIN workspaces w ON w.id = m.workspace_id
         WHERE w.slug = 'beta-site'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(members, [desk.admin]);
    assert_field(
        &desk
            .admin(path, json!({"name": "Other", "slug": "Beta Site"}))
            .await,
        "slug",
        "Value must be unique",
    );
}

#[sqlx::test]
async fn a_missing_tier_model_lands_on_its_tier_field(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let connection =
        json!({"kind": "llm-provider", "name": "O", "provider": "openai", "secret": "sk-1"});
    desk.admin("/api/settings/connections", connection).await;
    let state = desk
        .admin(
            "/api/settings/workspace/models",
            json!({"budgetUnit": "usd", "budgetAmount": "", "tier_cheap": "", "tier_standard": "", "tier_strong": ""}),
        )
        .await;
    let message = "This provider has no default; set a model id";
    assert_eq!(
        state["fields"],
        json!({"tier_cheap": message, "tier_standard": message, "tier_strong": message}),
        "{state}"
    );
}

#[sqlx::test]
async fn rotating_the_key_and_refreshing_prices_report_the_gateway_outcome(pool: PgPool) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"resources": []})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let (admin_url, prices_url) = (server.uri(), format!("{}/models.json", server.uri()));
    let desk = Desk::seed_with(
        pool.clone(),
        &[
            "--gateway-admin-url",
            &admin_url,
            "--gateway-config-dir",
            dir.path().to_str().unwrap(),
            "--prices-url",
            &prices_url,
        ],
    )
    .await;

    assert_saved(
        &desk
            .admin("/api/settings/workspace/key/rotate", json!({}))
            .await,
    );
    let key: Option<String> =
        sqlx::query_scalar("SELECT gateway_key FROM workspaces WHERE id = $1")
            .bind(desk.workspace)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(key.is_some_and(|sealed| !sealed.is_empty()));

    let refused = desk.admin("/api/settings/prices/refresh", json!({})).await;
    assert!(refused["error"].is_string(), "{refused}");
    let models: serde_json::Map<String, serde_json::Value> = (0..400)
        .map(|i| {
            (
                format!("m-{i}"),
                json!({"name": "M", "rates": {"input": "1", "output": "2"}}),
            )
        })
        .collect();
    server.reset().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "metadata": {"generatedAt": "2026-11-10T00:00:00Z"},
            "providers": {"filler": {"models": models}},
        })))
        .mount(&server)
        .await;
    std::fs::write(
        dir.path().join("config.yaml"),
        "config: {}\nllm: {models: []}\n",
    )
    .unwrap();
    assert_saved(&desk.admin("/api/settings/prices/refresh", json!({})).await);
}

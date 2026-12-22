#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use api_settings_support::{Desk, assert_error, assert_field, assert_saved};
use bauherr_forge::ForgeError;
use bauherr_forge::fake::{Failure, Op};
use common::{connection, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;

const SAVE: &str = "/api/settings/connections";

async fn github(desk: &Desk, secret: &str) -> i64 {
    let body = json!({"kind": "github", "name": "GitHub", "auth": "token", "secret": secret});
    assert_saved(&desk.admin(SAVE, body).await);
    sqlx::query_scalar("SELECT max(id) FROM connections WHERE kind = 'github'")
        .fetch_one(&desk.pool)
        .await
        .unwrap()
}

async fn capabilities(desk: &Desk, id: i64) -> Value {
    sqlx::query_scalar("SELECT COALESCE(capabilities, '{}') FROM connections WHERE id = $1")
        .bind(id)
        .fetch_one(&desk.pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_forge_connection_is_saved_sealed_and_kept_when_the_secret_is_left_blank(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let id = github(&desk, " ghp_plain ").await;
    let stored: String = sqlx::query_scalar("SELECT secret FROM connections WHERE id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(stored.starts_with("enc:v1:") && !stored.contains("ghp_plain"));

    let renamed =
        json!({"id": id.to_string(), "kind": "github", "name": "Renamed", "auth": "token"});
    assert_saved(&desk.admin(SAVE, renamed).await);
    let (name, kept): (String, String) =
        sqlx::query_as("SELECT name, secret FROM connections WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((name.as_str(), kept.as_str()), ("Renamed", stored.as_str()));
}

#[sqlx::test]
async fn the_connection_form_names_each_field_that_needs_attention(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    assert_field(
        &desk.admin(SAVE, json!({"kind": "svn", "name": "x"})).await,
        "kind",
        "This field has an invalid selection.",
    );
    assert_field(
        &desk
            .admin(SAVE, json!({"kind": "github", "name": " "}))
            .await,
        "name",
        "This field is required.",
    );
    let app = desk
        .admin(
            SAVE,
            json!({"kind": "github", "name": "App", "auth": "app", "appId": "x"}),
        )
        .await;
    assert_eq!(app["error"], "3 fields need attention");
    assert_eq!(
        app["fields"],
        json!({
            "appId": "Enter the number shown in GitHub.",
            "installationId": "Enter the number shown in GitHub.",
            "secret": "Paste the App private key."
        })
    );
    let other = workspace(&pool, "other").await;
    let foreign = connection(&pool, other, "github").await;
    let stolen =
        json!({"id": foreign.to_string(), "kind": "github", "name": "Mine", "auth": "token"});
    assert_error(&desk.admin(SAVE, stolen).await, "Not in this Workspace");
    assert_error(
        &desk
            .admin(
                SAVE,
                json!({"kind": "gitlab", "name": "L", "baseUrl": "http://insecure.example"}),
            )
            .await,
        "the GitLab base URL must be https",
    );
}

#[sqlx::test]
async fn an_llm_connection_is_saved_with_the_preset_fields_that_were_sent(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let body = json!({
        "kind": "llm-provider", "name": "Claude", "provider": "anthropic", "secret": "sk-ant-1",
        "writesMockups": "0"
    });
    assert_saved(&desk.admin(SAVE, body).await);
    let (provider, slug, config): (String, String, Value) = sqlx::query_as(
        "SELECT provider, slug, config FROM connections WHERE kind = 'llm-provider'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (provider.as_str(), slug.as_str()),
        ("anthropic", "anthropic")
    );
    assert_eq!(config["writesMockups"], "0");
    let tiers: Value = sqlx::query_scalar("SELECT model_by_tier FROM workspaces WHERE id = $1")
        .bind(desk.workspace)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(tiers["cheap"].as_str().unwrap().starts_with("anthropic/"));
}

#[sqlx::test]
async fn verifying_records_the_outcome_and_words_the_failure(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let id = github(&desk, "ghp_plain").await;
    let path = format!("/api/settings/connections/{id}/verify");

    assert_saved(&desk.admin(&path, json!({})).await);
    let verified = capabilities(&desk, id).await;
    assert_eq!(verified["verifiedAt"], "2026-11-19T10:00:00.000Z");

    desk.app.forge.fail(Failure {
        op: Op::Whoami,
        error: ForgeError::Unauthorized {
            message: "Bad credentials".to_owned(),
            status: 401,
        },
        repo: None,
        number: None,
        times: Some(1),
        after_effect: false,
    });
    assert_error(
        &desk.admin(&path, json!({})).await,
        "The forge did not accept the token: Bad credentials",
    );
    let failed = capabilities(&desk, id).await;
    assert_eq!(failed["lastError"], "Bad credentials");
    assert!(failed.get("verifiedAt").is_none());

    desk.app.forge.fail(Failure {
        op: Op::Whoami,
        error: ForgeError::Transient {
            message: "forge down".to_owned(),
            status: Some(503),
        },
        repo: None,
        number: None,
        times: Some(1),
        after_effect: false,
    });
    assert_error(
        &desk.admin(&path, json!({})).await,
        "Could not verify the token: forge down",
    );
}

#[sqlx::test]
async fn an_app_without_repositories_and_a_connection_without_secret_do_not_verify(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let app = json!({
        "kind": "github", "name": "App", "auth": "app", "appId": "1", "installationId": "2",
        "secret": "-----BEGIN KEY-----"
    });
    assert_saved(&desk.admin(SAVE, app).await);
    let app_id: i64 = sqlx::query_scalar("SELECT max(id) FROM connections")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_error(
        &desk
            .admin(
                &format!("/api/settings/connections/{app_id}/verify"),
                json!({}),
            )
            .await,
        "Could not verify the App credentials: the installation can not read any repository; \
         add repositories to the App installation",
    );
    let bare = connection(&pool, desk.workspace, "github").await;
    assert_error(
        &desk
            .admin(
                &format!("/api/settings/connections/{bare}/verify"),
                json!({}),
            )
            .await,
        &format!("Could not verify the token: connection {bare} has no secret"),
    );
}

#[sqlx::test]
async fn only_a_connection_of_the_workspace_verifies_and_an_llm_one_is_checked_again(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let other = workspace(&pool, "other").await;
    let foreign = connection(&pool, other, "github").await;
    assert_error(
        &desk
            .admin(
                &format!("/api/settings/connections/{foreign}/verify"),
                json!({}),
            )
            .await,
        "Not in this Workspace",
    );
    let llm =
        json!({"kind": "llm-provider", "name": "Claude", "provider": "anthropic", "secret": "k"});
    assert_saved(&desk.admin(SAVE, llm).await);
    let id: i64 = sqlx::query_scalar("SELECT id FROM connections WHERE kind = 'llm-provider'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_saved(
        &desk
            .admin(&format!("/api/settings/connections/{id}/verify"), json!({}))
            .await,
    );
}

#[sqlx::test]
async fn a_webhook_secret_is_shown_once_and_only_a_forge_has_one(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let id = github(&desk, "ghp_plain").await;
    let state = desk
        .admin(
            &format!("/api/settings/connections/{id}/webhook-secret"),
            json!({}),
        )
        .await;
    let secret = state["notice"].as_str().unwrap();
    assert!(secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()));
    let (has, stored): (bool, String) = sqlx::query_as(
        "SELECT webhook_secret IS NOT NULL, webhook_secret FROM connections WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(has && !stored.contains(secret));

    let llm =
        json!({"kind": "llm-provider", "name": "Claude", "provider": "anthropic", "secret": "k"});
    desk.admin(SAVE, llm).await;
    let llm_id: i64 = sqlx::query_scalar("SELECT id FROM connections WHERE kind = 'llm-provider'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_error(
        &desk
            .admin(
                &format!("/api/settings/connections/{llm_id}/webhook-secret"),
                json!({}),
            )
            .await,
        "Only forge Connections have a webhook.",
    );
    let other = workspace(&pool, "other").await;
    let foreign = connection(&pool, other, "github").await;
    assert_error(
        &desk
            .admin(
                &format!("/api/settings/connections/{foreign}/webhook-secret"),
                json!({}),
            )
            .await,
        "Not in this Workspace",
    );
}

#[sqlx::test]
async fn writes_mockups_is_stored_as_zero_or_one_only(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    for (sent, stored) in [("0", "0"), ("1", "1"), ("on", "1"), ("", "1")] {
        sqlx::query("DELETE FROM connections")
            .execute(&pool)
            .await
            .unwrap();
        let body = json!({
            "kind": "llm-provider", "name": "Claude", "provider": "anthropic", "secret": "sk-ant-1",
            "writesMockups": sent
        });
        assert_saved(&desk.admin(SAVE, body).await);
        let config: Value =
            sqlx::query_scalar("SELECT config FROM connections WHERE kind = 'llm-provider'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(config["writesMockups"], stored, "{sent:?}");
    }
}

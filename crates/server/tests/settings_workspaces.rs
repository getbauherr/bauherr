#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod gateway_support;

use std::collections::BTreeMap;

use bauherr_server::config::Keys;
use bauherr_server::gateway::Gateway;
use bauherr_server::settings::workspaces::{self, ModelsInput};
use bauherr_server::settings::{Error, Services};
use chrono::TimeDelta;
use common::{NOW, account, at, workspace};
use gateway_support::{gateway, keys};
use serde_json::json;
use sqlx::PgPool;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sv<'a>(pool: &'a PgPool, keys: &'a Keys, gw: &'a Gateway, minutes: i64) -> Services<'a> {
    Services {
        pool,
        keys,
        gateway: gw,
        now: at(NOW) + TimeDelta::minutes(minutes),
    }
}

fn said(error: &Error) -> String {
    match error {
        Error::Fields(fields) => fields
            .iter()
            .map(|f| format!("{}: {}", f.path, f.message))
            .collect::<Vec<_>>()
            .join("; "),
        other => other.to_string(),
    }
}

async fn llm(pool: &PgPool, ws: i64, provider: &str, slug: &str) {
    gateway_support::llm_connection(
        pool,
        ws,
        provider,
        slug,
        &json!({"awsRegion": "eu-west-1", "vertexProject": "p", "vertexRegion": "r"}),
        None,
    )
    .await;
}

#[sqlx::test(migrations = "./migrations")]
async fn creating_a_workspace_checks_name_slug_and_ambient(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw, 0);
    let creator = account(&pool, "c@x.test", "admin").await;

    let made = workspaces::create(&sv, creator, " Acme Corp ", "")
        .await
        .unwrap();
    assert_eq!(
        (made.name.as_str(), made.slug.as_str()),
        ("Acme Corp", "acme-corp")
    );
    let sealed: String = sqlx::query_scalar("SELECT gateway_key FROM workspaces WHERE id = $1")
        .bind(made.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(sealed.starts_with("enc:v1:"));
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM memberships WHERE account_id = $1 AND workspace_id = $2 AND scope = 'workspace')",
    )
    .bind(creator)
    .bind(made.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(member);

    for (name, slug, expected) in [
        ("Other", "acme-corp", "slug: Value must be unique"),
        ("Other", "!!", "slug: Use letters or digits"),
        ("  ", "x", "Name is required."),
    ] {
        let error = workspaces::create(&sv, creator, name, slug)
            .await
            .unwrap_err();
        assert_eq!(said(&error), expected);
    }
    llm(&pool, made.id, "bedrock-ambient", "ambient").await;
    let error = workspaces::create(&sv, creator, "Third", "")
        .await
        .unwrap_err();
    assert_eq!(
        said(&error),
        format!("name: {}", workspaces::AMBIENT_WORKSPACE_TAKEN)
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);

    workspaces::rename(&pool, made.id, "Renamed", at(NOW))
        .await
        .unwrap();
    assert_eq!(
        workspaces::find(&pool, made.id)
            .await
            .unwrap()
            .unwrap()
            .name,
        "Renamed"
    );
    assert_eq!(
        said(
            &workspaces::rename(&pool, made.id, " ", at(NOW))
                .await
                .unwrap_err()
        ),
        "name: This field is required."
    );
}

async fn mock_admin() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"resources": []})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    server
}

#[sqlx::test(migrations = "./migrations")]
async fn creating_a_workspace_registers_its_key_and_rolls_back_when_the_gateway_fails(
    pool: PgPool,
) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let server = mock_admin().await;
    let url = server.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    let sv = sv(&pool, &keys, &gw, 0);
    let creator = account(&pool, "c@x.test", "admin").await;
    workspaces::create(&sv, creator, "Acme", "").await.unwrap();
    let puts = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "PUT")
        .count();
    assert!(puts >= 1);

    let down = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&down)
        .await;
    let url = down.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    let sv = self::sv(&pool, &keys, &gw, 0);
    assert!(
        workspaces::create(&sv, creator, "Broken", "")
            .await
            .is_err()
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces WHERE slug = 'broken'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

fn models(unit: &str, amount: &str, tiers: [&str; 3]) -> ModelsInput {
    ModelsInput {
        budget_unit: unit.into(),
        budget_amount: amount.into(),
        cheap: tiers[0].into(),
        standard: tiers[1].into(),
        strong: tiers[2].into(),
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn saving_models_validates_the_budget_and_the_tiers(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw, 0);
    let ws = workspace(&pool, "a").await;

    workspaces::save_models(&sv, ws, &models("usd", "12.5", ["", "", ""]))
        .await
        .unwrap();
    let row = workspaces::find(&pool, ws).await.unwrap().unwrap();
    assert_eq!(row.budget_micro_usd_30d, Some(12_500_000));
    assert_eq!(row.budget_tokens_30d, Some(20_000_000));
    assert_eq!(row.model_by_tier.0["cheap"], "claude-haiku-5-5");

    workspaces::save_models(&sv, ws, &models("tokens", "", ["", "", ""]))
        .await
        .unwrap();
    let row = workspaces::find(&pool, ws).await.unwrap().unwrap();
    assert_eq!(
        (row.budget_unit.as_str(), row.budget_tokens_30d),
        ("tokens", None)
    );

    llm(&pool, ws, "anthropic", "anthropic").await;
    workspaces::save_models(&sv, ws, &models("usd", "1", ["x", "anthropic/y", ""]))
        .await
        .unwrap();
    let tiers = workspaces::find(&pool, ws)
        .await
        .unwrap()
        .unwrap()
        .model_by_tier
        .0;
    assert_eq!(
        tiers,
        BTreeMap::from([
            ("cheap".to_owned(), "anthropic/x".to_owned()),
            ("standard".to_owned(), "anthropic/y".to_owned()),
            ("strong".to_owned(), "anthropic/claude-opus-5-5".to_owned()),
        ])
    );

    for (input, expected) in [
        (
            models("usd", "abc", ["", "", ""]),
            "budgetUsd30d: Please enter a valid number.",
        ),
        (
            models("usd", "-1", ["", "", ""]),
            "budgetUsd30d: -1 is less than the min allowed Value of 0.",
        ),
        (
            models("tokens", "NaN", ["", "", ""]),
            "budgetTokens30d: Please enter a valid number.",
        ),
        (
            models("usd", "", ["", "anthropic/", ""]),
            "standard: must be <connection>/<model>, connection one of: anthropic",
        ),
    ] {
        assert_eq!(
            said(&workspaces::save_models(&sv, ws, &input).await.unwrap_err()),
            expected
        );
    }
    let after = workspaces::find(&pool, ws).await.unwrap().unwrap();
    assert_eq!(after.model_by_tier.0["cheap"], "anthropic/x");

    let other = workspace(&pool, "b").await;
    llm(&pool, other, "openai", "openai").await;
    let error = workspaces::save_models(&sv, other, &models("usd", "", ["", "", ""]))
        .await
        .unwrap_err();
    assert_eq!(
        said(&error),
        "tier_cheap: This provider has no default; set a model id; tier_standard: This provider has no default; set a model id; tier_strong: This provider has no default; set a model id"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn changing_the_budget_updates_the_key_at_the_gateway(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let server = mock_admin().await;
    let url = server.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    let sv = sv(&pool, &keys, &gw, 0);
    let creator = account(&pool, "c@x.test", "admin").await;
    let made = workspaces::create(&sv, creator, "Acme", "").await.unwrap();
    let before = server.received_requests().await.unwrap().len();
    workspaces::save_models(&sv, made.id, &models("usd", "7", ["", "", ""]))
        .await
        .unwrap();
    let mid = server.received_requests().await.unwrap().len();
    assert!(mid > before);
    workspaces::save_models(&sv, made.id, &models("usd", "7", ["", "", ""]))
        .await
        .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), mid);
}

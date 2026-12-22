#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod gateway_support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

use bauherr_server::config::Keys;
use bauherr_server::config::Secret;
use bauherr_server::gateway::Gateway;
use bauherr_server::settings::llm::{
    AMBIENT_ONE_WORKSPACE, IAM_SECRET_SHAPE, LlmInput, delete, republish, save,
};
use bauherr_server::settings::{Error, Services, workspaces};
use common::{NOW, account, at, workspace};
use gateway_support::{gateway, keys, seal};
use sqlx::PgPool;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sv<'a>(pool: &'a PgPool, keys: &'a Keys, gw: &'a Gateway) -> Services<'a> {
    Services {
        pool,
        keys,
        gateway: gw,
        now: at(NOW),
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

fn input(provider: &str, fields: &[(&str, &str)], secret: &str) -> LlmInput {
    LlmInput {
        name: provider.into(),
        provider: provider.into(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        secret: Secret::new(secret),
        ..LlmInput::default()
    }
}

async fn tiers(pool: &PgPool, ws: i64) -> (String, BTreeMap<String, String>) {
    let row = workspaces::find(pool, ws).await.unwrap().unwrap();
    (row.budget_unit, row.model_by_tier.0)
}

#[sqlx::test(migrations = "./migrations")]
async fn the_first_connection_sets_the_tiers_and_the_budget_unit(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw);
    let ws = workspace(&pool, "a").await;

    let first = save(&sv, ws, &input("anthropic", &[], "sk-1"))
        .await
        .unwrap();
    assert_eq!(first.slug.as_deref(), Some("anthropic"));
    assert!(first.has_secret);
    let (unit, map) = tiers(&pool, ws).await;
    assert_eq!(unit, "usd");
    assert_eq!(map["strong"], "anthropic/claude-opus-5-5");

    let second = save(&sv, ws, &input("anthropic", &[], "sk-2"))
        .await
        .unwrap();
    assert_eq!(second.slug.as_deref(), Some("anthropic-2"));
    assert_eq!(
        tiers(&pool, ws).await.1["cheap"],
        "anthropic/claude-haiku-5-5"
    );

    save(
        &sv,
        ws,
        &input("bedrock", &[("awsRegion", "eu-west-1")], "k"),
    )
    .await
    .unwrap();
    assert_eq!(tiers(&pool, ws).await.0, "tokens");
    let stored: Option<String> = sqlx::query_scalar("SELECT secret FROM connections WHERE id = $1")
        .bind(first.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(stored.is_some_and(|s| s.starts_with("enc:v1:") && !s.contains("sk-1")));
}

#[sqlx::test(migrations = "./migrations")]
async fn connection_rules_refuse_with_the_old_sentences(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw);
    let ws = workspace(&pool, "a").await;
    let other = workspace(&pool, "b").await;
    let base = save(&sv, ws, &input("anthropic", &[], "sk")).await.unwrap();

    let with_slug = |slug: &str| LlmInput {
        slug: Some(slug.into()),
        ..input("anthropic", &[], "sk")
    };
    let iam = |secret: &str| input("bedrock-iam", &[("awsRegion", "eu")], secret);
    let ambient_error = format!("provider: {AMBIENT_ONE_WORKSPACE}");
    let iam_error = format!("secret: {IAM_SECRET_SHAPE}");
    let cases: Vec<(i64, LlmInput, &str)> = vec![
        (
            ws,
            with_slug("anthropic"),
            "slug: already used by another Connection of this Workspace",
        ),
        (ws, with_slug("Bad_Slug"), "slug: only a-z, 0-9 and -"),
        (
            ws,
            LlmInput {
                id: Some(base.id),
                slug: Some("renamed".into()),
                ..input("anthropic", &[], "")
            },
            "slug: cannot change after create",
        ),
        (
            ws,
            LlmInput {
                name: " ".into(),
                ..input("anthropic", &[], "")
            },
            "name: This field is required.",
        ),
        (
            ws,
            input("nonsense", &[], ""),
            "provider: This field has an invalid selection.",
        ),
        (
            ws,
            input("bedrock", &[], "k"),
            "awsRegion: required for bedrock",
        ),
        (
            ws,
            input("foundry", &[("azureResource", "-bad host-/")], "k"),
            "azureResource: malformed value",
        ),
        (ws, iam("not json"), &iam_error),
        (
            other,
            LlmInput {
                id: Some(base.id),
                ..input("anthropic", &[], "")
            },
            "Not in this Workspace",
        ),
        (
            ws,
            input("bedrock-ambient", &[("awsRegion", "eu")], ""),
            &ambient_error,
        ),
    ];
    for (workspace, form, expected) in cases {
        let error = save(&sv, workspace, &form).await.unwrap_err();
        assert_eq!(said(&error), expected, "{form:?}");
    }
    let ok = iam(r#"{"accessKeyId":"a","secretAccessKey":"b"}"#);
    save(&sv, ws, &ok).await.unwrap();
}

#[sqlx::test(migrations = "./migrations")]
async fn the_ambient_identity_needs_a_single_workspace(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw);
    let ws = workspace(&pool, "a").await;
    let ambient = input("bedrock-ambient", &[("awsRegion", "eu")], "");
    save(&sv, ws, &ambient).await.unwrap();
    workspace(&pool, "b").await;
    let error = save(
        &sv,
        ws,
        &input("bedrock-ambient", &[("awsRegion", "eu")], ""),
    )
    .await
    .unwrap_err();
    assert_eq!(said(&error), format!("provider: {AMBIENT_ONE_WORKSPACE}"));
}

#[sqlx::test(migrations = "./migrations")]
async fn a_racing_workspace_and_ambient_connection_never_both_win(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw);
    let creator = account(&pool, "c@x.test", "admin").await;
    let ws = workspace(&pool, "a").await;
    let ambient = input("bedrock-ambient", &[("awsRegion", "eu")], "");
    let (made, saved) = tokio::join!(
        workspaces::create(&sv, creator, "Second", ""),
        save(&sv, ws, &ambient)
    );
    assert!(made.is_ok() != saved.is_ok(), "{made:?} {saved:?}");
    let (workspaces, ambients): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM workspaces),
                (SELECT count(*) FROM connections WHERE provider = 'bedrock-ambient')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(workspaces == 1 || ambients == 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_connection_a_tier_points_at_cannot_be_deleted(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw);
    let ws = workspace(&pool, "a").await;
    let first = save(&sv, ws, &input("anthropic", &[], "k")).await.unwrap();
    let second = save(&sv, ws, &input("bedrock", &[("awsRegion", "eu")], "k"))
        .await
        .unwrap();

    assert_eq!(
        delete(&sv, ws, first.id).await.unwrap_err().to_string(),
        "Connection \"anthropic\" is used by the tier(s) cheap, standard, strong; point them at another Connection first"
    );
    assert_eq!(
        delete(&sv, ws + 1, second.id)
            .await
            .unwrap_err()
            .to_string(),
        "not found"
    );
    delete(&sv, ws, second.id).await.unwrap();
    assert_eq!(tiers(&pool, ws).await.0, "usd");
}

#[sqlx::test(migrations = "./migrations")]
async fn publishing_writes_the_key_file_and_renders_the_models(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    std::fs::write(dir.path().join("config.yaml"), "llm:\n  models: []\n").unwrap();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"resources": []})),
        )
        .mount(&server)
        .await;
    let url = server.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    let sv = sv(&pool, &keys, &gw);
    let ws = workspace(&pool, "a").await;

    let made = save(&sv, ws, &input("anthropic", &[], "sk-secret"))
        .await
        .unwrap();
    let file = dir.path().join("providers/ws-a.anthropic.key");
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "sk-secret");
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let config = std::fs::read_to_string(dir.path().join("config.yaml")).unwrap();
    assert!(config.contains("ws-a/anthropic/"), "{config}");

    std::fs::remove_file(&file).unwrap();
    republish(&sv, ws, made.id).await.unwrap();
    assert!(file.exists());
    assert_eq!(
        republish(&sv, ws + 1, made.id)
            .await
            .unwrap_err()
            .to_string(),
        "Not in this Workspace"
    );

    sqlx::query("UPDATE workspaces SET model_by_tier = '{}' WHERE id = $1")
        .bind(ws)
        .execute(&pool)
        .await
        .unwrap();
    delete(&sv, ws, made.id).await.unwrap();
    assert!(!file.exists());
    let config = std::fs::read_to_string(dir.path().join("config.yaml")).unwrap();
    assert!(!config.contains("ws-a/anthropic/"), "{config}");
}

#[test]
fn model_options_merge_defaults_catalog_and_retired_models() {
    use bauherr_server::gateway::catalog::ListedModel;
    use bauherr_server::gateway::providers::Preset;
    use bauherr_server::settings::views::{ModelChoice, model_options};

    let listed = |provider: &str, id: &str, name: &str, deprecated: bool| ListedModel {
        provider: provider.into(),
        id: id.into(),
        name: name.into(),
        deprecated,
    };
    let catalog = [
        listed("anthropic", "claude-haiku-5-5", "Haiku", false),
        listed("anthropic", "claude-new", "New", false),
        listed("anthropic", "claude-old", "Old", true),
        listed("openai", "gpt", "GPT", false),
    ];
    let current = [
        "claude-haiku-5-5".to_owned(),
        "retired".to_owned(),
        String::new(),
    ];
    let got = model_options(
        Preset::Anthropic,
        &["claude-haiku-5-5", "claude-sonnet-5-5"],
        &catalog,
        &current,
    )
    .unwrap();
    assert_eq!(
        got,
        [
            ModelChoice::Labeled("claude-haiku-5-5".into(), "Haiku (claude-haiku-5-5)".into()),
            ModelChoice::Id("claude-sonnet-5-5".into()),
            ModelChoice::Labeled("claude-new".into(), "New (claude-new)".into()),
            ModelChoice::Labeled(
                "retired".into(),
                "retired (no longer in the price catalog)".into()
            ),
        ]
    );
    assert_eq!(
        model_options(Preset::Bedrock, &[], &catalog, &current),
        None
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn the_models_view_shows_the_first_connections_tiers_bare(pool: PgPool) {
    use bauherr_server::settings::views::load_workspace_settings;
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw);
    let ws = workspace(&pool, "a").await;
    let view = load_workspace_settings(&pool, &gw, ws).await.unwrap();
    assert_eq!((view.tiers_required, view.gateway_on), (false, false));
    assert_eq!(view.placeholders.cheap, "claude-haiku-5-5");
    save(&sv, ws, &input("openai", &[], "k")).await.unwrap();
    sqlx::query("UPDATE workspaces SET model_by_tier = '{\"cheap\":\"openai/m1\",\"standard\":\"openai/m2\",\"strong\":\"x\"}', budget_micro_usd_30d = 2500000 WHERE id = $1")
        .bind(ws)
        .execute(&pool)
        .await
        .unwrap();
    let view = load_workspace_settings(&pool, &gw, ws).await.unwrap();
    assert!(view.tiers_required);
    assert_eq!(view.model_by_tier["cheap"], "m1");
    assert_eq!(view.model_by_tier["strong"], "x");
    assert_eq!(view.budget_usd30d, Some(2.5));
}

async fn gateway_server(messages: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"resources": []})),
        )
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(messages))
        .mount(&server)
        .await;
    server
}

async fn give_key(pool: &PgPool, ws: i64) {
    sqlx::query("UPDATE workspaces SET gateway_key = $2 WHERE id = $1")
        .bind(ws)
        .bind(seal("sk-bauherr-0123"))
        .execute(pool)
        .await
        .unwrap();
}

async fn capabilities(pool: &PgPool, id: i64) -> serde_json::Value {
    sqlx::query_scalar("SELECT capabilities FROM connections WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn verifying_records_the_time_or_the_last_error(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    std::fs::write(dir.path().join("config.yaml"), "llm:\n  models: []\n").unwrap();
    let ws = workspace(&pool, "a").await;
    give_key(&pool, ws).await;

    let ok = gateway_server(200).await;
    let url = ok.uri();
    let gw = gateway(
        dir.path(),
        &["--gateway-admin-url", &url, "--gateway-url", &url],
    );
    let made = save(&sv(&pool, &keys, &gw), ws, &input("anthropic", &[], "sk"))
        .await
        .unwrap();
    let caps = capabilities(&pool, made.id).await;
    assert!(caps.get("verifiedAt").is_some() && caps.get("lastError").is_none());
    let posted = ok.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&posted.last().unwrap().body).unwrap();
    assert_eq!(body["model"], "ws-a/anthropic/claude-haiku-5-5");

    let refusing = gateway_server(401).await;
    let url = refusing.uri();
    let gw = gateway(
        dir.path(),
        &["--gateway-admin-url", &url, "--gateway-url", &url],
    );
    republish(&sv(&pool, &keys, &gw), ws, made.id)
        .await
        .unwrap();
    let caps = capabilities(&pool, made.id).await;
    assert!(caps.get("verifiedAt").is_none());
    assert_eq!(caps["lastError"], "HTTP 401");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_unit_flip_reaches_the_gateway_and_a_failing_gateway_saves_nothing(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    std::fs::write(dir.path().join("config.yaml"), "llm:\n  models: []\n").unwrap();
    let ws = workspace(&pool, "a").await;
    give_key(&pool, ws).await;
    let server = gateway_server(200).await;
    let url = server.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    let sv = sv(&pool, &keys, &gw);
    save(&sv, ws, &input("anthropic", &[], "k")).await.unwrap();

    let tokens_budgets = |requests: Vec<wiremock::Request>| {
        requests
            .iter()
            .filter(|r| r.method.as_str() == "PUT")
            .filter(|r| String::from_utf8_lossy(&r.body).contains("\"Tokens\""))
            .count()
    };
    assert_eq!(tokens_budgets(server.received_requests().await.unwrap()), 0);
    let second = save(&sv, ws, &input("bedrock", &[("awsRegion", "eu")], "k"))
        .await
        .unwrap();
    assert_eq!(tiers(&pool, ws).await.0, "tokens");
    assert!(tokens_budgets(server.received_requests().await.unwrap()) >= 1);

    delete(&sv, ws, second.id).await.unwrap();
    assert_eq!(tiers(&pool, ws).await.0, "usd");
    let usd_after = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "PUT")
        .filter(|r| String::from_utf8_lossy(&r.body).contains("\"USD\""))
        .count();
    assert!(usd_after >= 3, "{usd_after}");

    let down = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&down)
        .await;
    let url = down.uri();
    let gw = gateway(dir.path(), &["--gateway-admin-url", &url]);
    let failing = self::sv(&pool, &keys, &gw);
    assert!(
        save(&failing, ws, &input("bedrock", &[("awsRegion", "eu")], "k"))
            .await
            .is_err()
    );
    assert_eq!(tiers(&pool, ws).await.0, "usd");
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM connections WHERE workspace_id = $1")
        .bind(ws)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_resave_keeps_the_mockup_setting_and_a_forge_connection_is_refused(pool: PgPool) {
    let (keys, dir) = (keys(), tempfile::tempdir().unwrap());
    let gw = gateway(dir.path(), &[]);
    let sv = sv(&pool, &keys, &gw);
    let ws = workspace(&pool, "a").await;
    let made = save(
        &sv,
        ws,
        &LlmInput {
            writes_mockups: Some("0".into()),
            ..input("anthropic", &[], "k")
        },
    )
    .await
    .unwrap();
    save(
        &sv,
        ws,
        &LlmInput {
            id: Some(made.id),
            name: "renamed".into(),
            ..input("anthropic", &[], "")
        },
    )
    .await
    .unwrap();
    let config: serde_json::Value =
        sqlx::query_scalar("SELECT config FROM connections WHERE id = $1")
            .bind(made.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(config["writesMockups"], "0");

    let forge: i64 = sqlx::query_scalar(
        "INSERT INTO connections (workspace_id, name, kind, config) VALUES ($1, 'g', 'github', '{}') RETURNING id",
    )
    .bind(ws)
    .fetch_one(&pool)
    .await
    .unwrap();
    let error = save(
        &sv,
        ws,
        &LlmInput {
            id: Some(forge),
            ..input("anthropic", &[], "")
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.to_string(), "A Connection cannot change its kind.");
    let error = republish(&sv, ws, forge).await.unwrap_err();
    assert_eq!(error.to_string(), "Not in this Workspace");
}

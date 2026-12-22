#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use bauherr_forge::ForgeKind;
use bauherr_server::config::{Keys, Secret};
use bauherr_server::error::ApiError;
use bauherr_server::forge_io::connect::{
    ConnectError, ConnectionInput, Connector, FieldError, Limits, connection_input,
    credential_name, forge_config, is_github_app, web_origin,
};
use bauherr_server::forge_io::reader::reader_for;
use bauherr_server::secrets;
use bauherr_server::state::Forges;
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const APP_KEY: &str = include_str!("../../forge/tests/fixtures/github_app_test_key.pem");

fn keys() -> Arc<Keys> {
    Arc::new(Keys {
        secret_key: Secret::new("unused"),
        encryption_key: Secret::new("test-key"),
    })
}

fn config(value: &Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn input(kind: ForgeKind, value: &Value, secret: Option<&str>) -> ConnectionInput {
    ConnectionInput {
        id: 1,
        kind,
        config: config(value),
        secret: secret.map(Secret::new),
        capabilities: Map::new(),
    }
}

async fn store(pool: &PgPool, connection: i64, config: &Value, secret: Option<&str>) {
    let sealed = secret.map(|plain| secrets::encrypt(&keys(), plain).unwrap());
    sqlx::query("UPDATE connections SET config = $2, secret = $3 WHERE id = $1")
        .bind(connection)
        .bind(config)
        .bind(sealed)
        .execute(pool)
        .await
        .unwrap();
}

async fn seeded(pool: &PgPool, kind: &str) -> (Connector, i64) {
    let workspace = common::workspace(pool, "alpha").await;
    let id = common::connection(pool, workspace, kind).await;
    (Connector::new(pool.clone(), keys()), id)
}

#[test]
fn the_web_origin_is_github_com_or_the_gitlab_base_url() {
    let cases = [
        (ForgeKind::Github, json!({}), Ok("https://github.com")),
        (ForgeKind::Gitlab, json!({}), Ok("https://gitlab.com")),
        (
            ForgeKind::Gitlab,
            json!({ "baseUrl": "" }),
            Ok("https://gitlab.com"),
        ),
        (
            ForgeKind::Gitlab,
            json!({ "baseUrl": "https://git.example.com/" }),
            Ok("https://git.example.com"),
        ),
        (
            ForgeKind::Gitlab,
            json!({ "baseUrl": "https://host.example/gitlab/" }),
            Ok("https://host.example/gitlab"),
        ),
        (
            ForgeKind::Gitlab,
            json!({ "baseUrl": "http://git.example.com" }),
            Err("the GitLab base URL must be https"),
        ),
        (
            ForgeKind::Gitlab,
            json!({ "baseUrl": "not a url" }),
            Err("Invalid URL"),
        ),
    ];
    for (kind, given, expected) in cases {
        let origin = web_origin(kind, &config(&given)).map_err(|e| e.to_string());
        assert_eq!(
            origin,
            expected.map(str::to_owned).map_err(str::to_owned),
            "{given}"
        );
    }
}

#[test]
fn a_github_app_needs_both_numbers() {
    let cases = [
        (
            ForgeKind::Github,
            json!({ "appId": "1", "installationId": "2" }),
            true,
        ),
        (ForgeKind::Github, json!({ "appId": "1" }), false),
        (
            ForgeKind::Github,
            json!({ "appId": "", "installationId": "2" }),
            false,
        ),
        (ForgeKind::Github, json!({}), false),
        (
            ForgeKind::Gitlab,
            json!({ "appId": "1", "installationId": "2" }),
            false,
        ),
    ];
    for (kind, given, app) in cases {
        let config = config(&given);
        assert_eq!(is_github_app(kind, &config), app, "{given}");
        let name = if app {
            "the App credentials"
        } else {
            "the token"
        };
        assert_eq!(credential_name(kind, &config), name);
    }
}

fn form(fields: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
    move |name| {
        fields
            .iter()
            .find(|(key, _)| *key == name)
            .map_or_else(String::new, |(_, value)| (*value).to_owned())
    }
}

fn fields(result: Result<Map<String, Value>, ConnectError>) -> Vec<(&'static str, &'static str)> {
    match result {
        Err(ConnectError::Fields(errors)) => errors
            .into_iter()
            .map(|FieldError { path, message }| (path, message))
            .collect(),
        other => panic!("expected field errors, got {other:?}"),
    }
}

#[test]
fn the_connection_form_is_checked_per_forge() {
    let gitlab = forge_config(
        None,
        ForgeKind::Gitlab,
        form(&[("baseUrl", "https://g.example/x/")]),
    );
    assert_eq!(
        gitlab.unwrap(),
        config(&json!({ "baseUrl": "https://g.example/x" }))
    );
    let plain = forge_config(
        None,
        ForgeKind::Gitlab,
        form(&[("baseUrl", "http://g.example")]),
    );
    assert_eq!(
        plain.unwrap_err().to_string(),
        "the GitLab base URL must be https"
    );

    let token = forge_config(None, ForgeKind::Github, form(&[("auth", "token")]));
    assert_eq!(token.unwrap(), Map::new());

    let app = form(&[
        ("auth", "app"),
        ("appId", "12"),
        ("installationId", "34"),
        ("secret", "pem"),
    ]);
    assert_eq!(
        forge_config(None, ForgeKind::Github, app).unwrap(),
        config(&json!({ "appId": "12", "installationId": "34" }))
    );

    let wrong = form(&[("auth", "app"), ("appId", "x1"), ("installationId", "")]);
    let number = "Enter the number shown in GitHub.";
    assert_eq!(
        fields(forge_config(None, ForgeKind::Github, wrong)),
        [
            ("appId", number),
            ("installationId", number),
            ("secret", "Paste the App private key."),
        ]
    );
}

#[test]
fn an_edited_connection_keeps_its_api_url_and_its_app_key() {
    let before = input(
        ForgeKind::Github,
        &json!({ "apiUrl": "https://ghe.example/api/v3", "appId": "1", "installationId": "2" }),
        Some("pem"),
    );
    let keep = form(&[("auth", "app"), ("appId", "1"), ("installationId", "9")]);
    assert_eq!(
        forge_config(Some(&before), ForgeKind::Github, keep).unwrap(),
        config(&json!({
            "apiUrl": "https://ghe.example/api/v3",
            "appId": "1",
            "installationId": "9",
        }))
    );

    let to_token = form(&[("auth", "token")]);
    assert_eq!(
        fields(forge_config(Some(&before), ForgeKind::Github, to_token)),
        [("secret", "Enter a personal access token.")]
    );
    let with_token = form(&[("auth", "token"), ("secret", "ghp")]);
    assert_eq!(
        forge_config(Some(&before), ForgeKind::Github, with_token).unwrap(),
        config(&json!({ "apiUrl": "https://ghe.example/api/v3" }))
    );
}

#[sqlx::test]
async fn the_connection_input_opens_the_secret_of_a_forge_connection(pool: PgPool) {
    let (_, id) = seeded(&pool, "github").await;
    store(
        &pool,
        id,
        &json!({ "apiUrl": "https://ghe.example" }),
        Some("ghp_secret"),
    )
    .await;

    let found = connection_input(&pool, &keys(), id).await.unwrap().unwrap();
    assert_eq!(found.kind, ForgeKind::Github);
    assert_eq!(found.secret.unwrap().expose(), "ghp_secret");
    assert_eq!(found.config["apiUrl"], "https://ghe.example");
    assert!(found.capabilities.is_empty());

    store(&pool, id, &json!({}), None).await;
    let bare = connection_input(&pool, &keys(), id).await.unwrap().unwrap();
    assert!(bare.secret.is_none());
    assert!(
        connection_input(&pool, &keys(), id + 1)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn a_model_provider_is_no_forge_connection(pool: PgPool) {
    let workspace = common::workspace(&pool, "alpha").await;
    let provider: i64 = sqlx::query_scalar(
        "INSERT INTO connections (workspace_id, name, kind, provider, slug)
         VALUES ($1, 'm', 'llm-provider', 'anthropic', 'm') RETURNING id",
    )
    .bind(workspace)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        connection_input(&pool, &keys(), provider)
            .await
            .unwrap()
            .is_none()
    );
    let connector = Connector::new(pool.clone(), keys());
    assert!(matches!(
        connector.forge(provider).await,
        Err(ApiError::NotFound)
    ));
}

#[sqlx::test]
async fn the_forge_of_a_connection_needs_a_secret_and_a_row(pool: PgPool) {
    let (connector, id) = seeded(&pool, "github").await;
    assert!(matches!(
        connector.forge(id + 1).await,
        Err(ApiError::NotFound)
    ));
    let error = connector.forge(id).await.err().unwrap();
    assert!(matches!(error, ApiError::Internal(_)));
    assert_eq!(error.to_string(), format!("connection {id} has no secret"));
}

#[sqlx::test]
async fn a_github_connection_talks_to_its_api_url_with_its_token(pool: PgPool) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/user"))
        .and(header("authorization", "Bearer ghp_secret"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-limit", "5000")
                .insert_header("x-ratelimit-remaining", "4000")
                .set_body_json(json!({ "login": "jo" })),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (connector, id) = seeded(&pool, "github").await;
    store(
        &pool,
        id,
        &json!({ "apiUrl": server.uri() }),
        Some("ghp_secret"),
    )
    .await;

    let forge = connector.forge(id).await.unwrap();
    assert_eq!(forge.budget(), None);
    assert_eq!(forge.whoami().await.unwrap().as_deref(), Some("jo"));
    assert_eq!(forge.budget().unwrap().remaining, 4000);

    let reader = reader_for(&connector, id).await.unwrap();
    assert_eq!(reader.budget().unwrap().remaining, 4000);
}

#[sqlx::test]
async fn a_gitlab_connection_needs_an_https_base_url(pool: PgPool) {
    let (connector, id) = seeded(&pool, "gitlab").await;
    store(
        &pool,
        id,
        &json!({ "baseUrl": "https://git.example.com/x" }),
        Some("glpat"),
    )
    .await;
    assert!(connector.forge(id).await.is_ok());

    store(
        &pool,
        id,
        &json!({ "baseUrl": "http://git.example.com" }),
        Some("glpat"),
    )
    .await;
    let error = connector.forge(id).await.err().unwrap();
    assert_eq!(error.to_string(), "the GitLab base URL must be https");
    assert_eq!(error.status(), axum::http::StatusCode::BAD_REQUEST);
}

async fn app_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/app/installations/34/access_tokens"))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({ "token": "ghs_installation", "expires_at": "2099-01-01T00:00:00Z" }),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/installation/repositories"))
        .and(header("authorization", "Bearer ghs_installation"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "repositories": [{ "full_name": "acme/app", "default_branch": "main" }],
        })))
        .mount(&server)
        .await;
    server
}

fn app_config(server: &MockServer) -> Value {
    json!({ "apiUrl": server.uri(), "appId": "12", "installationId": "34" })
}

#[sqlx::test]
async fn a_github_app_fetches_one_installation_token_for_forge_and_git(pool: PgPool) {
    let server = app_server().await;
    let (connector, id) = seeded(&pool, "github").await;
    store(&pool, id, &app_config(&server), Some(APP_KEY)).await;
    let connection = connection_input(&pool, &keys(), id).await.unwrap().unwrap();

    let first = connector.forge(id).await.unwrap();
    let second = connector.forge(id).await.unwrap();
    assert!(std::ptr::addr_eq(Arc::as_ptr(&first), Arc::as_ptr(&second)));
    assert_eq!(first.whoami().await.unwrap(), None);
    assert_eq!(first.list_repositories().await.unwrap().len(), 1);
    assert_eq!(
        connector.git_token(&connection).await.unwrap(),
        "ghs_installation"
    );
}

#[sqlx::test]
async fn a_new_app_key_is_a_new_client(pool: PgPool) {
    let server = MockServer::start().await;
    let (connector, id) = seeded(&pool, "github").await;
    store(&pool, id, &app_config(&server), Some(APP_KEY)).await;
    let first = connector.forge(id).await.unwrap();
    store(
        &pool,
        id,
        &app_config(&server),
        Some(&format!("{APP_KEY}\n")),
    )
    .await;
    let second = connector.forge(id).await.unwrap();
    assert!(!std::ptr::addr_eq(
        Arc::as_ptr(&first),
        Arc::as_ptr(&second)
    ));
}

#[sqlx::test]
async fn tighter_limits_build_a_client_of_their_own(pool: PgPool) {
    let server = MockServer::start().await;
    let (connector, id) = seeded(&pool, "github").await;
    store(&pool, id, &app_config(&server), Some(APP_KEY)).await;
    let connection = connection_input(&pool, &keys(), id).await.unwrap().unwrap();
    let shared = connector.build(&connection, Limits::default()).unwrap();
    let tight = Limits {
        max_retries: Some(0),
        timeout: Some(std::time::Duration::from_secs(3)),
    };
    let own = connector.build(&connection, tight).unwrap();
    assert!(!std::ptr::addr_eq(Arc::as_ptr(&shared), Arc::as_ptr(&own)));
}

#[sqlx::test]
async fn git_uses_the_token_itself_without_an_app(pool: PgPool) {
    let (connector, _) = seeded(&pool, "github").await;
    let token = input(ForgeKind::Github, &json!({}), Some("ghp_secret"));
    assert_eq!(connector.git_token(&token).await.unwrap(), "ghp_secret");
    let bare = input(ForgeKind::Gitlab, &json!({}), None);
    assert_eq!(
        connector.git_token(&bare).await.unwrap_err().to_string(),
        "connection 1 has no secret"
    );
}

#[sqlx::test]
async fn verifying_an_app_needs_a_repository_and_a_token_needs_its_user(pool: PgPool) {
    let server = app_server().await;
    let (connector, _) = seeded(&pool, "github").await;
    let app = input(ForgeKind::Github, &app_config(&server), Some(APP_KEY));
    connector.verify(&app).await.unwrap();

    let empty = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/app/installations/34/access_tokens"))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({ "token": "ghs_installation", "expires_at": "2099-01-01T00:00:00Z" }),
        ))
        .mount(&empty)
        .await;
    Mock::given(method("GET"))
        .and(path("/installation/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "repositories": [] })))
        .mount(&empty)
        .await;
    let app = input(ForgeKind::Github, &app_config(&empty), Some(APP_KEY));
    assert_eq!(
        connector.verify(&app).await.unwrap_err().to_string(),
        "the installation can not read any repository; add repositories to the App installation"
    );

    let users = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/user"))
        .respond_with(ResponseTemplate::new(401).set_body_string("Bad credentials"))
        .expect(1)
        .mount(&users)
        .await;
    let token = input(
        ForgeKind::Github,
        &json!({ "apiUrl": users.uri() }),
        Some("bad"),
    );
    let error = connector.verify(&token).await.unwrap_err();
    assert!(matches!(
        error,
        ConnectError::Forge(bauherr_forge::ForgeError::Unauthorized { status: 401, .. })
    ));
}

#[cfg(feature = "fake-forge")]
#[sqlx::test]
async fn the_fake_forge_answers_every_connection_even_without_a_secret(pool: PgPool) {
    use bauherr_forge::fake::FakeForge;
    let fake = Arc::new(FakeForge::default());
    let workspace = common::workspace(&pool, "alpha").await;
    let id = common::connection(&pool, workspace, "gitlab").await;
    let connector = Connector::new(pool.clone(), keys()).with_fake(fake);

    let forge = connector.forge(id).await.unwrap();
    assert_eq!(forge.whoami().await.unwrap().as_deref(), Some("factory"));
    assert!(matches!(
        connector.forge(id + 1).await,
        Err(ApiError::NotFound)
    ));
}

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod github_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use bauherr_forge::github::Auth;
use bauherr_forge::http::{Options, Seams, Shared};
use bauherr_forge::{Forge, ForgeError, ForgeRead};
use chrono::{DateTime, TimeZone, Utc};
use github_support::{github_at, options};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PKCS8: &str = include_str!("fixtures/github_app_test_key.pem");
const PKCS1: &str = include_str!("fixtures/github_app_test_key.pkcs1.pem");
const PUBLIC: &str = include_str!("fixtures/github_app_test_key.pub.pem");

static CLOCK: AtomicI64 = AtomicI64::new(0);

fn clock() -> DateTime<Utc> {
    Utc.timestamp_opt(CLOCK.load(Ordering::SeqCst), 0).unwrap()
}

fn app(server: &MockServer, pem: &str, timeout: Duration) -> Auth {
    app_at(server, pem, timeout, Utc::now)
}

fn app_at(server: &MockServer, pem: &str, timeout: Duration, now: fn() -> DateTime<Utc>) -> Auth {
    let options = Options {
        timeout,
        seams: Seams {
            now,
            ..Seams::default()
        },
        ..Options::default()
    };
    Auth::app("42", "7", pem, Some(&server.uri()), &options).unwrap()
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    iat: i64,
    exp: i64,
}

fn minted(token: &str, expires_at: &str) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(json!({"token": token, "expires_at": expires_at}))
}

/// One test: the clock is process-wide.
#[tokio::test]
async fn app_token_is_a_signed_rs256_jwt_exchange_cached_until_five_minutes_before_expiry() {
    let start = Utc.with_ymd_and_hms(2026, 10, 29, 12, 0, 0).unwrap();
    CLOCK.store(start.timestamp(), Ordering::SeqCst);
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/app/installations/7/access_tokens"))
        .respond_with(|_: &wiremock::Request| minted("ghs_1", "2026-10-29T13:00:00Z"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/app/installations/7/access_tokens"))
        .respond_with(minted("ghs_2", "2026-10-29T14:00:00Z"))
        .mount(&server)
        .await;

    let auth = app_at(&server, PKCS8, Duration::from_secs(30), clock);
    assert!(auth.is_app());
    assert_eq!(auth.token().await.unwrap(), "ghs_1");
    CLOCK.fetch_add(30 * 60, Ordering::SeqCst);
    assert_eq!(auth.token().await.unwrap(), "ghs_1");
    CLOCK.fetch_add(26 * 60, Ordering::SeqCst);
    assert_eq!(auth.token().await.unwrap(), "ghs_2");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    let bearer = requests[0]
        .headers
        .get("authorization")
        .unwrap()
        .to_str()
        .unwrap();
    let jwt = bearer.strip_prefix("Bearer ").unwrap();
    let header = jsonwebtoken::decode_header(jwt).unwrap();
    assert_eq!(header.alg, Algorithm::RS256);
    let mut validation = Validation::new(Algorithm::RS256);
    validation.validate_exp = false;
    validation.required_spec_claims.clear();
    let claims = jsonwebtoken::decode::<Claims>(
        jwt,
        &DecodingKey::from_rsa_pem(PUBLIC.as_bytes()).unwrap(),
        &validation,
    )
    .unwrap()
    .claims;
    assert_eq!(claims.iss, "42");
    assert_eq!(claims.iat, start.timestamp() - 60);
    assert!(claims.exp - claims.iat <= 600);
    assert_eq!(
        requests[0].headers.get("accept").unwrap(),
        "application/vnd.github+json"
    );
    assert_eq!(requests[0].body.len(), 0);

    let pkcs1 = app_at(&server, PKCS1, Duration::from_secs(30), clock);
    assert_eq!(pkcs1.token().await.unwrap(), "ghs_2");
}

#[tokio::test]
async fn a_refused_token_request_names_the_status_and_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).set_body_string("Bad credentials"))
        .mount(&server)
        .await;
    let error = app(&server, PKCS8, Duration::from_secs(30))
        .token()
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ForgeError::Unauthorized { message, status: 401 } if message == "GitHub POST access_tokens -> 401: Bad credentials"),
        "{error:?}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    let flaky = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&flaky)
        .await;
    app(&flaky, PKCS8, Duration::from_secs(30))
        .token()
        .await
        .unwrap_err();
    assert_eq!(flaky.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_token_request_times_out_with_the_host_in_the_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(minted("late", "2030-01-01T00:00:00Z").set_delay(Duration::from_millis(600)))
        .mount(&server)
        .await;
    let error = app(&server, PKCS8, Duration::from_millis(50))
        .token()
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ForgeError::Transient { message, status: None } if message.starts_with("127.0.0.1 request timed out after")),
        "{error:?}"
    );
}

#[tokio::test]
async fn an_unreadable_private_key_is_refused_when_the_auth_is_built() {
    let result = Auth::app("1", "2", "not a key", None, &Options::default());
    assert!(matches!(result, Err(ForgeError::Unexpected { .. })));
}

#[tokio::test]
async fn an_app_connection_sends_its_installation_token_lists_installation_repositories_and_has_no_login()
 {
    let server = MockServer::start().await;
    CLOCK.store(
        Utc.with_ymd_and_hms(2026, 10, 29, 12, 0, 0)
            .unwrap()
            .timestamp(),
        Ordering::SeqCst,
    );
    Mock::given(method("POST"))
        .and(path("/app/installations/7/access_tokens"))
        .respond_with(minted("ghs_x", "2099-01-01T00:00:00Z"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/installation/repositories"))
        .and(header("authorization", "Bearer ghs_x"))
        .and(header("x-github-api-version", "2022-11-28"))
        .and(header("user-agent", "bauherr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"total_count": 1, "repositories": [
                {"full_name": "o/r", "default_branch": "main", "html_url": "https://github.com/o/r"}
            ]}),
        ))
        .mount(&server)
        .await;
    let github = bauherr_forge::github::Github::new(
        bauherr_forge::github::GithubConfig {
            api_url: Some(server.uri()),
            auth: app(&server, PKCS8, Duration::from_secs(30)),
            options: options(),
        },
        Arc::new(Shared::default()),
    );
    assert_eq!(github.whoami().await.unwrap(), None);
    let repos = github.list_repositories().await.unwrap();
    assert_eq!(repos[0].full_name, "o/r");
    assert_eq!(github.auth().token().await.unwrap(), "ghs_x");
    let forge: Arc<dyn Forge> = Arc::new(github);
    assert!(forge.budget().is_none());
}

#[tokio::test]
async fn a_personal_access_token_is_its_own_bearer() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/user"))
        .and(header("authorization", "Bearer pat-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "factory"})))
        .mount(&server)
        .await;
    let github = github_at(&server, Auth::pat("pat-1"));
    assert_eq!(github.whoami().await.unwrap().as_deref(), Some("factory"));
}

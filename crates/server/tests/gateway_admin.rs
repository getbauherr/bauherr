#![allow(clippy::unwrap_used, clippy::expect_used)]

mod gateway_support;

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use bauherr_server::gateway::admin::{KeyWorkspace, new_key};
use bauherr_server::gateway::{Gateway, GatewayError};
use bauherr_server::secrets::decrypt;
use gateway_support::{database_url, gateway, keys, seal, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const KEYS: &str = "/api/config/resources/llm.apiKey";

fn ws(slug: &str) -> KeyWorkspace {
    KeyWorkspace {
        id: 1,
        slug: slug.to_owned(),
        gateway_key: Some(seal("sk-bauherr-0123")),
        budget_unit: "usd".to_owned(),
        budget_micro_usd_30d: None,
        budget_tokens_30d: None,
    }
}

fn listed(resources: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "resources": resources }))
}

fn admin(server: &MockServer, dir: &std::path::Path, flags: &[&str]) -> Gateway {
    let url = server.uri();
    let mut all = vec!["--gateway-admin-url", url.as_str()];
    all.extend_from_slice(flags);
    gateway(dir, &all)
}

fn bodies(requests: &[Request], verb: &str) -> Vec<(String, Value)> {
    requests
        .iter()
        .filter(|r| r.method.as_str() == verb)
        .map(|r| {
            (
                r.url.path().to_owned(),
                serde_json::from_slice(&r.body).unwrap_or(Value::Null),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_new_workspace_gets_its_key_and_an_owner_session_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(KEYS))
        .respond_with(listed(&json!([])))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(KEYS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let session_file = dir.path().join("run/session.key");
    let gateway = admin(
        &server,
        dir.path(),
        &["--session-key-file", session_file.to_str().unwrap()],
    );

    gateway.ensure_key(&keys(), &ws("acme")).await.unwrap();

    let puts = bodies(&server.received_requests().await.unwrap(), "PUT");
    assert_eq!(puts.len(), 2);
    let monthly = |unit: &str, amount: Value, exceeded: &str| {
        json!([{"name": "monthly", "limit": {"unit": unit, "amount": amount},
                "window": {"rolling": "30d"}, "onBudgetExceeded": exceeded}])
    };
    assert_eq!(
        puts[0].1,
        json!({"resources": [{"value": {
            "key": "sk-bauherr-0123",
            "metadata": {"name": "workspace-acme", "user": "workspace-acme"},
            "allowedModels": ["ws-acme/*"],
            "budgets": monthly("USD", json!(50), "Block"),
        }}]})
    );
    let session = &puts[1].1["resources"][0]["value"];
    assert_eq!(
        session["metadata"],
        json!({"name": "workspace-acme-session", "user": "workspace-acme", "kind": "owner-session"})
    );
    assert_eq!(
        session["allowedModels"],
        json!(["sub/*", "claude-*", "ws-acme/*"])
    );
    assert_eq!(session["budgets"], monthly("USD", json!(100), "Audit"));
    let key = session["key"].as_str().unwrap();
    assert!(key.starts_with("sk-bauherr-") && key.len() == "sk-bauherr-".len() + 48);
    assert_eq!(std::fs::read_to_string(&session_file).unwrap(), key);
    assert_eq!(
        std::fs::metadata(&session_file)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[tokio::test]
async fn an_existing_key_is_updated_in_place_and_keeps_its_session_key_unless_rotated() {
    let server = MockServer::start().await;
    let existing = json!([
        {"id": "k1", "value": {"key": "old", "metadata": {"name": "workspace-acme"}}},
        {"id": "k2", "value": {"key": "sk-session-kept", "metadata": {"name": "workspace-acme-session"}}},
    ]);
    Mock::given(method("GET"))
        .and(path(KEYS))
        .respond_with(listed(&existing))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let gateway = admin(&server, dir.path(), &[]);

    gateway.ensure_key(&keys(), &ws("acme")).await.unwrap();
    assert_eq!(
        gateway.ensure_session_key("acme", false).await.unwrap(),
        "sk-session-kept"
    );
    let rotated = gateway.ensure_session_key("acme", true).await.unwrap();
    assert_ne!(rotated, "sk-session-kept");

    let puts = bodies(&server.received_requests().await.unwrap(), "PUT");
    let at: Vec<&str> = puts.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        at,
        [
            format!("{KEYS}/k1"),
            format!("{KEYS}/k2"),
            format!("{KEYS}/k2"),
            format!("{KEYS}/k2")
        ]
    );
    assert_eq!(puts[1].1["value"]["key"], "sk-session-kept");
    assert_eq!(puts[3].1["value"]["key"], rotated.as_str());
}

#[tokio::test]
async fn the_budget_follows_the_unit_and_amount_of_the_workspace() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(listed(&json!([])))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let gateway = admin(&server, dir.path(), &[]);
    let amount = |puts: &[(String, Value)], at: usize| {
        puts[at].1["resources"][0]["value"]["budgets"][0]["limit"].clone()
    };

    let tokens = KeyWorkspace {
        budget_unit: "tokens".to_owned(),
        ..ws("t")
    };
    let fractional = KeyWorkspace {
        budget_micro_usd_30d: Some(12_500_000),
        ..ws("f")
    };
    let capped = KeyWorkspace {
        budget_tokens_30d: Some(1_000),
        ..tokens.clone()
    };
    for w in [&tokens, &fractional, &capped] {
        gateway.ensure_key(&keys(), w).await.unwrap();
    }
    let puts = bodies(&server.received_requests().await.unwrap(), "PUT");
    assert_eq!(
        amount(&puts, 0),
        json!({"unit": "Tokens", "amount": 20_000_000})
    );
    assert_eq!(amount(&puts, 2), json!({"unit": "USD", "amount": 12.5}));
    assert_eq!(amount(&puts, 4), json!({"unit": "Tokens", "amount": 1000}));
}

#[tokio::test]
async fn a_workspace_without_a_key_cannot_get_one_and_an_unconfigured_gateway_refuses() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let gateway = admin(&server, dir.path(), &[]);
    let without = KeyWorkspace {
        gateway_key: None,
        ..ws("acme")
    };
    let error = gateway.ensure_key(&keys(), &without).await.unwrap_err();
    assert_eq!(error.to_string(), "workspace acme has no gateway key");
    assert!(server.received_requests().await.unwrap().is_empty());

    let off = self::gateway(dir.path(), &[]);
    assert!(!off.enabled());
    assert!(matches!(
        off.delete_key("acme").await,
        Err(GatewayError::Off)
    ));
}

#[tokio::test]
async fn server_errors_are_retried_up_to_four_attempts_and_client_errors_are_not() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(KEYS))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(KEYS))
        .respond_with(listed(&json!([])))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let gateway = admin(&server, dir.path(), &[]);
    gateway.delete_key("acme").await.unwrap();
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        4,
        "three tries for the first list, one per name after"
    );

    let failing = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&failing)
        .await;
    let error = admin(&failing, dir.path(), &[])
        .delete_key("acme")
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), format!("gateway GET {KEYS}: 502"));
    assert_eq!(failing.received_requests().await.unwrap().len(), 4);

    let refusing = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&refusing)
        .await;
    let error = admin(&refusing, dir.path(), &[])
        .delete_key("acme")
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), format!("gateway GET {KEYS}: 404"));
    assert_eq!(refusing.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_call_that_never_answers_fails_within_the_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(listed(&json!([])).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let gateway = admin(&server, dir.path(), &["--gateway-admin-timeout-ms", "50"]);
    let started = std::time::Instant::now();
    let error = gateway.delete_key("x").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("gateway GET {KEYS}: network error")
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn deleting_removes_both_keys_and_only_those() {
    let server = MockServer::start().await;
    let all = json!([
        {"id": "a", "value": {"metadata": {"name": "workspace-acme"}}},
        {"id": "b", "value": {"metadata": {"name": "workspace-acme-session"}}},
        {"id": "c", "value": {"metadata": {"name": "workspace-other"}}},
    ]);
    Mock::given(method("GET"))
        .respond_with(listed(&all))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    admin(&server, dir.path(), &[])
        .delete_key("acme")
        .await
        .unwrap();
    let deleted: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "DELETE")
        .map(|r| r.url.path().to_owned())
        .collect();
    assert_eq!(deleted, [format!("{KEYS}/a"), format!("{KEYS}/b")]);
}

#[test]
fn generated_keys_are_prefixed_hex_and_never_repeat() {
    let (a, b) = (new_key().unwrap(), new_key().unwrap());
    assert_ne!(a, b);
    let hex = a.strip_prefix("sk-bauherr-").unwrap();
    assert_eq!(hex.len(), 48);
    assert!(
        hex.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
}

#[sqlx::test]
async fn rotating_stores_a_new_encrypted_key_and_hands_it_to_the_gateway(pool: PgPool) {
    let id = workspace(&pool, "acme").await;
    sqlx::query("UPDATE workspaces SET gateway_key = $1 WHERE id = $2")
        .bind(seal("sk-bauherr-old"))
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(listed(&json!([])))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();

    admin(&server, dir.path(), &[])
        .rotate_key(&pool, &keys(), id)
        .await
        .unwrap();

    let stored: String = sqlx::query_scalar("SELECT gateway_key FROM workspaces WHERE id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let new = decrypt(&keys(), &stored).unwrap();
    assert!(new.starts_with("sk-bauherr-") && new != "sk-bauherr-old");
    let puts = bodies(&server.received_requests().await.unwrap(), "PUT");
    assert_eq!(puts[0].1["resources"][0]["value"]["key"], new.as_str());
}

#[sqlx::test]
async fn the_budget_status_sums_the_last_thirty_days_of_the_workspace_key_and_is_cached(
    pool: PgPool,
) {
    sqlx::query(
        "CREATE TABLE request_logs (id serial PRIMARY KEY, started_at timestamptz NOT NULL DEFAULT now(),
            completed_at timestamptz, cost numeric, agentgateway_user text)",
    )
    .execute(&pool)
    .await
    .unwrap();
    for (user, cost, age) in [
        ("workspace-acme", 1.5, "1 day"),
        ("workspace-acme", 2.25, "29 days"),
        ("workspace-acme", 9.0, "31 days"),
        ("workspace-other", 9.0, "1 day"),
    ] {
        sqlx::query("INSERT INTO request_logs (completed_at, cost, agentgateway_user) VALUES (now() - $1::interval, $2::numeric, $3)")
            .bind(age)
            .bind(cost)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    let server = MockServer::start().await;
    let key = json!([{"id": "a", "value": {"metadata": {"name": "workspace-acme"},
        "budgets": [{"limit": {"unit": "USD", "amount": 50}}]}}]);
    Mock::given(method("GET"))
        .respond_with(listed(&key))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let url = database_url(&pool);
    let gateway = admin(
        &server,
        dir.path(),
        &["--gateway-database-url", url.as_str()],
    );

    let status = gateway.budget_status("acme").await.unwrap();
    assert!((status.spent_usd - 3.75).abs() < 1e-9);
    assert_eq!(status.limit_usd, Some(50.0));
    sqlx::query("DELETE FROM request_logs")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        gateway.budget_status("acme").await.unwrap(),
        status,
        "answered from the minute cache"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

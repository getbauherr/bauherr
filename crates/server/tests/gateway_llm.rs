#![allow(clippy::unwrap_used, clippy::expect_used)]

mod gateway_support;

use std::collections::BTreeMap;
use std::sync::Arc;

use bauherr_server::gateway::GatewayLlm;
use bauherr_server::gateway::llm::{TierModelsError, resolve_tier_models, tier_models};
use bauherr_server::state::{ChatRole, ChatTurn, Llm, LlmError, Tier};
use chrono::Utc;
use gateway_support::{gateway, gateway_config, keys, llm_connection, seal, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn set(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn a_tier_with_a_model_names_it_and_one_without_takes_the_default_on_the_first_connection() {
    let all = set(&[
        ("cheap", "greenpt/glm-5.3-flash"),
        ("standard", "anthropic/claude-sonnet-5-5"),
        ("strong", "x/y"),
    ]);
    let models = resolve_tier_models("acme", &all, None).unwrap();
    assert_eq!(
        (
            models.cheap.as_str(),
            models.standard.as_str(),
            models.strong.as_str()
        ),
        (
            "ws-acme/greenpt/glm-5.3-flash",
            "ws-acme/anthropic/claude-sonnet-5-5",
            "ws-acme/x/y"
        )
    );

    let partly = set(&[("standard", "anthropic/claude-sonnet-5-5"), ("cheap", "")]);
    let models = resolve_tier_models("acme", &partly, Some("main")).unwrap();
    assert_eq!(models.cheap, "ws-acme/main/claude-haiku-5-5");
    assert_eq!(models.standard, "ws-acme/anthropic/claude-sonnet-5-5");
    assert_eq!(models.strong, "ws-acme/main/claude-opus-5-5");
    assert_eq!(models.get(Tier::Strong), models.strong);
}

#[test]
fn without_any_connection_the_first_unset_tier_is_named() {
    let error = resolve_tier_models("acme", &set(&[("cheap", "a/b")]), None).unwrap_err();
    assert!(matches!(error, TierModelsError::NoConnection(_)));
    assert_eq!(
        error.to_string(),
        "Workspace acme has no LLM provider Connection for tier \"standard\""
    );
}

#[sqlx::test]
async fn the_tier_models_of_a_workspace_come_from_its_row_and_its_first_llm_connection(
    pool: PgPool,
) {
    let id = workspace(&pool, "acme").await;
    sqlx::query("UPDATE workspaces SET model_by_tier = '{\"cheap\": null, \"strong\": \"x/y\"}' WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        tier_models(&pool, id).await,
        Err(TierModelsError::NoConnection(_))
    ));
    llm_connection(&pool, id, "greenpt", "second", &json!({}), Some("k")).await;
    llm_connection(&pool, id, "anthropic", "third", &json!({}), Some("k")).await;
    sqlx::query("UPDATE connections SET created_at = now()")
        .execute(&pool)
        .await
        .unwrap();

    let models = tier_models(&pool, id).await.unwrap();

    assert_eq!(models.cheap, "ws-acme/second/claude-haiku-5-5");
    assert_eq!(models.strong, "ws-acme/x/y");
}

struct Fixture {
    server: MockServer,
    llm: GatewayLlm,
    workspace: i64,
    _dir: tempfile::TempDir,
}

async fn fixture(pool: &PgPool, tiers: &Value, with_key: bool) -> Fixture {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let url = server.uri();
    let config = gateway_config(dir.path(), &["--gateway-url", url.as_str()]);
    let workspace = workspace(pool, "acme").await;
    sqlx::query("UPDATE workspaces SET model_by_tier = $1, gateway_key = $2 WHERE id = $3")
        .bind(tiers)
        .bind(with_key.then(|| seal("sk-bauherr-plain")))
        .bind(workspace)
        .execute(pool)
        .await
        .unwrap();
    llm_connection(
        pool,
        workspace,
        "anthropic",
        "anthropic",
        &json!({}),
        Some("k"),
    )
    .await;
    Fixture {
        llm: GatewayLlm::new(pool.clone(), Arc::new(keys()), &config),
        server,
        workspace,
        _dir: dir,
    }
}

fn tiers() -> Value {
    json!({"cheap": "anthropic/claude-haiku-5-5", "standard": "anthropic/claude-sonnet-5-5", "strong": "anthropic/claude-opus-5-5"})
}

fn turns() -> Vec<ChatTurn> {
    vec![
        ChatTurn {
            role: ChatRole::User,
            content: "hello".to_owned(),
        },
        ChatTurn {
            role: ChatRole::Assistant,
            content: "hi".to_owned(),
        },
        ChatTurn {
            role: ChatRole::User,
            content: "again".to_owned(),
        },
    ]
}

#[sqlx::test]
async fn the_model_of_the_tier_answers_through_the_gateway_with_the_key_of_the_workspace(
    pool: PgPool,
) {
    let f = fixture(&pool, &tiers(), true).await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(header("authorization", "Bearer sk-bauherr-plain"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "content": [{"type": "thinking"}, {"type": "text", "text": "{\"ok\":true}"}, {"type": "text", "text": "later"}]
        })))
        .mount(&f.server)
        .await;

    let answer = f
        .llm
        .complete(f.workspace, Tier::Strong, "be brief", &turns())
        .await
        .unwrap();

    assert_eq!(answer, "{\"ok\":true}");
    let sent = f.server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "model": "ws-acme/anthropic/claude-opus-5-5",
            "max_tokens": 4000,
            "system": "be brief",
            "messages": [
                {"role": "user", "content": "hello"},
                {"role": "assistant", "content": "hi"},
                {"role": "user", "content": "again"},
            ],
        })
    );
}

#[sqlx::test]
async fn an_answer_without_text_is_empty_and_a_failure_status_is_unavailable(pool: PgPool) {
    let f = fixture(&pool, &tiers(), true).await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"content": []})))
        .up_to_n_times(1)
        .mount(&f.server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(529))
        .mount(&f.server)
        .await;

    assert_eq!(
        f.llm
            .complete(f.workspace, Tier::Standard, "s", &turns())
            .await
            .unwrap(),
        ""
    );
    assert_eq!(
        f.llm
            .complete(f.workspace, Tier::Standard, "s", &turns())
            .await,
        Err(LlmError::ModelUnavailable(
            "The model did not answer (HTTP 529). Try again.".to_owned()
        ))
    );
}

#[sqlx::test]
async fn a_gateway_that_cannot_be_reached_is_unavailable_not_a_crash(pool: PgPool) {
    let mut f = fixture(&pool, &tiers(), true).await;
    let dir = tempfile::tempdir().unwrap();
    let config = gateway_config(dir.path(), &["--gateway-url", "http://127.0.0.1:1"]);
    f.llm = GatewayLlm::new(pool.clone(), Arc::new(keys()), &config);
    assert!(matches!(
        f.llm
            .complete(f.workspace, Tier::Cheap, "s", &turns())
            .await,
        Err(LlmError::ModelUnavailable(_))
    ));
}

#[sqlx::test]
async fn what_is_missing_before_a_call_is_reported_as_not_connected_or_unavailable(pool: PgPool) {
    let no_key = fixture(&pool, &tiers(), false).await;
    assert_eq!(
        no_key
            .llm
            .complete(no_key.workspace, Tier::Cheap, "s", &turns())
            .await,
        Err(LlmError::ModelNotConnected(
            "This Workspace has no gateway key yet.".to_owned()
        ))
    );
    assert!(no_key.server.received_requests().await.unwrap().is_empty());

    let dir = tempfile::tempdir().unwrap();
    let off = GatewayLlm::new(
        pool.clone(),
        Arc::new(keys()),
        &gateway_config(dir.path(), &[]),
    );
    assert_eq!(
        off.complete(no_key.workspace, Tier::Cheap, "s", &turns())
            .await,
        Err(LlmError::ModelNotConnected(
            "The model gateway is not set up: connect a model provider first.".to_owned()
        ))
    );

    sqlx::query("DELETE FROM connections")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE workspaces SET model_by_tier = '{}', gateway_key = $1")
        .bind(seal("k"))
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        no_key
            .llm
            .complete(no_key.workspace, Tier::Cheap, "s", &turns())
            .await,
        Err(LlmError::ModelUnavailable(
            "Workspace acme has no LLM provider Connection for tier \"cheap\"".to_owned()
        ))
    );
}

#[sqlx::test]
async fn a_workspace_that_does_not_exist_is_unavailable(pool: PgPool) {
    let f = fixture(&pool, &tiers(), true).await;
    assert!(matches!(
        f.llm
            .complete(f.workspace + 1, Tier::Cheap, "s", &turns())
            .await,
        Err(LlmError::ModelUnavailable(_))
    ));
}

#[tokio::test]
async fn a_provider_check_sends_one_token_and_tries_three_times() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(header("authorization", "Bearer sk-1"))
        .respond_with(ResponseTemplate::new(401))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let url = server.uri();
    let gateway = gateway(dir.path(), &["--gateway-url", url.as_str()]);
    let now = Utc::now();

    assert_eq!(
        gateway
            .verify_provider("acme", "sk-1", "anthropic/claude-haiku-5-5", now)
            .await,
        Ok(now)
    );

    let sent = server.received_requests().await.unwrap();
    assert_eq!(sent.len(), 3);
    assert_eq!(
        serde_json::from_slice::<Value>(&sent[2].body).unwrap(),
        json!({"model": "ws-acme/anthropic/claude-haiku-5-5", "max_tokens": 1,
               "messages": [{"role": "user", "content": "ok"}]})
    );
}

#[tokio::test]
async fn a_provider_check_that_keeps_failing_reports_the_last_status_or_the_network() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let url = server.uri();
    let refused = gateway(dir.path(), &["--gateway-url", url.as_str()]);
    assert_eq!(
        refused.verify_provider("a", "k", "m", Utc::now()).await,
        Err("HTTP 403".to_owned())
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 3);

    for flags in [&["--gateway-url", "http://127.0.0.1:1"][..], &[][..]] {
        let down = gateway(dir.path(), flags);
        assert_eq!(
            down.verify_provider("a", "k", "m", Utc::now()).await,
            Err("network error".to_owned())
        );
    }
}

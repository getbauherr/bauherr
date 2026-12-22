#![allow(clippy::unwrap_used, clippy::expect_used)]

mod gateway_support;

use bauherr_server::gateway::GatewayError;
use bauherr_server::gateway::health::{
    GatewayHealth, KNOWN_REQUEST_LOG_MIGRATION, down_message, ready_url,
};
use bauherr_server::gateway::instance_state::get_state;
use bauherr_server::gateway::usage::{RequestLog, RequestQuery};
use chrono::{DateTime, Utc};
use gateway_support::{database_url, gateway};
use serde_json::json;
use sqlx::PgPool;

fn at(iso: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(iso).unwrap().to_utc()
}

async fn request_log(pool: &PgPool) {
    sqlx::query(
        "CREATE TABLE request_logs (id serial PRIMARY KEY, started_at timestamptz NOT NULL DEFAULT now(),
            completed_at timestamptz, http_status int, cost numeric, input_tokens int, output_tokens int,
            gen_ai_request_model text, agentgateway_user text, attributes_json jsonb)",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[allow(clippy::too_many_arguments)]
async fn log(
    pool: &PgPool,
    started: &str,
    user: &str,
    attributes: serde_json::Value,
    cost: Option<f64>,
    status: i32,
    model: &str,
) {
    sqlx::query(
        "INSERT INTO request_logs (started_at, http_status, cost, input_tokens, output_tokens, agentgateway_user,
            attributes_json, gen_ai_request_model) VALUES ($1, $2, $3::numeric, 100, 20, $4, $5, $6)",
    )
    .bind(at(started))
    .bind(status)
    .bind(cost)
    .bind(user)
    .bind(attributes)
    .bind(model)
    .execute(pool)
    .await
    .unwrap();
}

fn query(sessions: &[&str], runs: &[&str]) -> RequestQuery {
    RequestQuery {
        user: "workspace-alpha".to_owned(),
        sessions: sessions.iter().map(|s| (*s).to_owned()).collect(),
        runs: runs.iter().map(|s| (*s).to_owned()).collect(),
        from: at("2026-11-20T10:00:00Z"),
        to: at("2026-11-20T11:00:00Z"),
    }
}

#[sqlx::test]
async fn requests_are_those_of_the_key_in_the_window_that_carry_a_session_or_run_asked_for(
    pool: PgPool,
) {
    request_log(&pool).await;
    let s1 = json!({"agentgateway.session": "s1"});
    log(
        &pool,
        "2026-11-20T10:05:00Z",
        "workspace-alpha",
        s1.clone(),
        Some(0.5),
        200,
        "sub/claude-sonnet-5-5",
    )
    .await;
    log(
        &pool,
        "2026-11-20T10:10:00Z",
        "workspace-alpha",
        s1.clone(),
        None,
        529,
        "ws-alpha/openrouter/qwen3",
    )
    .await;
    log(
        &pool,
        "2026-11-20T10:20:00Z",
        "workspace-alpha",
        json!({"run": "7"}),
        Some(0.25),
        200,
        "claude-haiku-5-5",
    )
    .await;
    log(
        &pool,
        "2026-11-20T10:30:00Z",
        "workspace-alpha",
        json!({"run": "8"}),
        Some(9.0),
        200,
        "x",
    )
    .await;
    log(
        &pool,
        "2026-11-20T10:30:00Z",
        "workspace-beta",
        s1.clone(),
        Some(9.0),
        200,
        "x",
    )
    .await;
    log(
        &pool,
        "2026-11-20T09:59:59Z",
        "workspace-alpha",
        s1.clone(),
        Some(9.0),
        200,
        "x",
    )
    .await;
    log(
        &pool,
        "2026-11-20T11:00:01Z",
        "workspace-alpha",
        s1,
        Some(9.0),
        200,
        "x",
    )
    .await;
    log(
        &pool,
        "2026-11-20T10:40:00Z",
        "workspace-alpha",
        json!({"agentgateway.session": "other"}),
        Some(9.0),
        200,
        "x",
    )
    .await;
    let url = database_url(&pool);
    let dir = tempfile::tempdir().unwrap();
    let gateway = gateway(dir.path(), &["--gateway-database-url", url.as_str()]);

    let found = gateway.requests(&query(&["s1"], &["7"])).await.unwrap();

    let summary: Vec<_> = found
        .iter()
        .map(|r| {
            (
                r.at,
                r.cost,
                r.session.as_deref(),
                r.run.as_deref(),
                r.model.as_deref(),
                r.failed,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                at("2026-11-20T10:05:00Z"),
                Some(0.5),
                Some("s1"),
                None,
                Some("sub/claude-sonnet-5-5"),
                false
            ),
            (
                at("2026-11-20T10:10:00Z"),
                None,
                Some("s1"),
                None,
                Some("ws-alpha/openrouter/qwen3"),
                true
            ),
            (
                at("2026-11-20T10:20:00Z"),
                Some(0.25),
                None,
                Some("7"),
                Some("claude-haiku-5-5"),
                false
            ),
        ]
    );
    assert_eq!((found[0].input_tokens, found[0].output_tokens), (100, 20));
}

#[sqlx::test]
async fn nothing_asked_for_means_nothing_read(pool: PgPool) {
    let dir = tempfile::tempdir().unwrap();
    let no_database = gateway(dir.path(), &[]);
    assert_eq!(no_database.requests(&query(&[], &[])).await.unwrap(), []);
    assert!(matches!(
        no_database.requests(&query(&["s1"], &[])).await,
        Err(GatewayError::NoRequestLog)
    ));
    assert!(matches!(
        no_database.prune_request_logs().await,
        Err(GatewayError::NoRequestLog)
    ));
    drop(pool);
}

#[sqlx::test]
async fn pruning_deletes_requests_older_than_the_retention(pool: PgPool) {
    request_log(&pool).await;
    for age in ["1 day", "9 days", "11 days", "400 days"] {
        sqlx::query("INSERT INTO request_logs (started_at) VALUES (now() - $1::interval)")
            .bind(age)
            .execute(&pool)
            .await
            .unwrap();
    }
    let url = database_url(&pool);
    let dir = tempfile::tempdir().unwrap();
    let gateway = gateway(
        dir.path(),
        &[
            "--gateway-database-url",
            url.as_str(),
            "--request-log-retention-days",
            "10",
        ],
    );
    assert_eq!(gateway.prune_request_logs().await.unwrap(), 2);
    assert_eq!(gateway.prune_request_logs().await.unwrap(), 0);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM request_logs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 2);
}

#[test]
fn a_gateway_that_is_down_tells_the_operator_what_to_do_and_never_to_downgrade() {
    assert_eq!(down_message(true, Some(99)), None);
    let plain = "The gateway does not answer. Check `docker compose logs gateway`.";
    assert_eq!(down_message(false, None).as_deref(), Some(plain));
    assert_eq!(
        down_message(false, Some(KNOWN_REQUEST_LOG_MIGRATION)).as_deref(),
        Some(plain)
    );
    assert_eq!(
        down_message(false, Some(4)).as_deref(),
        Some(
            "The gateway is not running and its database is newer (migration 4) than this image knows (3). \
             Never downgrade the gateway image: start the version you ran before, or a newer one."
        )
    );
}

#[sqlx::test]
async fn a_check_probes_readiness_on_port_15021_and_stores_what_it_found(pool: PgPool) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:15021") else {
        eprintln!("skipped: port 15021 is taken on this machine");
        return;
    };
    let server = MockServer::builder().listener(listener).start().await;
    Mock::given(method("GET"))
        .and(path("/healthz/ready"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    sqlx::query("CREATE TABLE _agentgateway_request_log_migrations (version bigint)")
        .execute(&pool)
        .await
        .unwrap();
    let url = database_url(&pool);
    let dir = tempfile::tempdir().unwrap();
    let gateway = gateway(
        dir.path(),
        &[
            "--gateway-database-url",
            url.as_str(),
            "--gateway-url",
            "http://127.0.0.1:4000/ignored/path",
        ],
    );

    let health = gateway
        .check(&pool, at("2026-11-19T10:00:00Z"))
        .await
        .unwrap();
    assert_eq!(
        (health.up, health.message, health.migration),
        (true, None, None),
        "an empty log has no migration"
    );

    drop(server);
    for version in [1, 4, 2] {
        sqlx::query("INSERT INTO _agentgateway_request_log_migrations VALUES ($1)")
            .bind(version)
            .execute(&pool)
            .await
            .unwrap();
    }
    let health = gateway
        .check(&pool, at("2026-11-19T10:01:00Z"))
        .await
        .unwrap();
    assert_eq!(health.checked_at, "2026-11-19T10:01:00.000Z");
    assert!(!health.up);
    assert_eq!(health.migration, Some(4));
    assert!(health.message.unwrap().contains("migration 4"));
    let stored: GatewayHealth = get_state(&pool, "gateway").await.unwrap().unwrap();
    assert_eq!((stored.up, stored.migration), (false, Some(4)));
    let raw: serde_json::Value =
        sqlx::query_scalar("SELECT value FROM instance_state WHERE key = 'gateway'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(raw["checkedAt"], "2026-11-19T10:01:00.000Z");
    assert_eq!(raw["up"], false);
}

#[test]
fn the_readiness_probe_is_the_gateway_host_on_port_15021() {
    for (gateway_url, probe) in [
        (
            "http://gateway:4000/ignored/path",
            Some("http://gateway:15021/healthz/ready"),
        ),
        (
            "https://gw.example.com",
            Some("https://gw.example.com:15021/healthz/ready"),
        ),
        ("not a url", None),
    ] {
        assert_eq!(
            ready_url(gateway_url).map(|url| url.to_string()).as_deref(),
            probe,
            "{gateway_url}"
        );
    }
}

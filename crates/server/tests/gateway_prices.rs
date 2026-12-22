#![allow(clippy::unwrap_used, clippy::expect_used)]

mod gateway_support;

use bauherr_server::gateway::catalog::{Catalog, convert_catalog, refusal};
use bauherr_server::gateway::prices::{PriceStatus, Refresh, load_model_list, load_price_status};
use chrono::{DateTime, Utc};
use gateway_support::{gateway, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const URL_PATH: &str = "/model-catalog.json";

fn at(iso: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(iso).unwrap().to_utc()
}

fn source(n: usize, extra: &Value) -> Value {
    let mut models = json!({
        "claude-new-1": {
            "name": "Claude New 1",
            "released": "2026-11-09",
            "rates": {"input": "8", "output": "40", "cacheRead": "0.2", "cacheWrite": "10",
                      "cacheWriteDetails": {"1h": "16", "5d": "99"}},
            "tiers": [
                {"serviceTier": "fast", "rates": {"input": "16", "output": "80"}},
                {"contextOver": 200_000, "rates": {"input": "16", "output": "60"}},
                {"serviceTier": "flex", "rates": {"input": "4", "output": "20"}},
            ],
            "capabilities": {"weird": true},
        },
    });
    models
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let filler: serde_json::Map<String, Value> = (0..n)
        .map(|i| {
            (
                format!("m-{i}"),
                json!({"name": format!("M {i}"), "rates": {"input": "1", "output": "2"}}),
            )
        })
        .collect();
    json!({
        "metadata": {"generatedAt": "2026-11-10T00:00:00Z"},
        "providers": {"anthropic": {"models": models}, "filler": {"models": filler}},
    })
}

fn catalog(n: usize, extra: &Value) -> Catalog {
    convert_catalog(&source(n, extra)).unwrap().catalog
}

#[test]
fn the_converter_keeps_name_text_rates_and_understood_tiers_and_drops_the_rest() {
    let converted = convert_catalog(&source(400, &json!({}))).unwrap();
    let model = &converted.catalog.providers["anthropic"].models["claude-new-1"];
    assert_eq!(
        serde_json::to_value(model).unwrap(),
        json!({
            "name": "Claude New 1",
            "rates": {"input": "8", "output": "40", "cacheRead": "0.2", "cacheWrite": "10",
                      "cacheWriteDetails": {"1h": "16"}},
            "tiers": [
                {"contextOver": 200_000, "rates": {"input": "16", "output": "60"}},
                {"serviceTier": "flex", "rates": {"input": "4", "output": "20"}},
            ],
        })
    );
    let text = serde_json::to_string(&converted.catalog).unwrap();
    for gone in ["fast", "capabilities", "released", "weird", "5d"] {
        assert!(!text.contains(gone), "{gone}");
    }
    assert_eq!(
        converted.catalog.metadata.generated_at,
        "2026-11-10T00:00:00Z"
    );
    assert_eq!(converted.list.len(), 401);
}

#[test]
fn the_converter_skips_malformed_entries_and_rejects_a_body_that_is_no_catalog() {
    let bad = json!({
        "metadata": {"generatedAt": "2026-11-10T00:00:00Z"},
        "providers": {
            "x": {"models": {
                "ok": {"rates": {"input": "1", "output": "2"}},
                "bad name!": {"rates": {"input": "1", "output": "2"}},
                "norates": {"name": "n"},
                "huge": {"rates": {"input": "99999999", "output": "1"}},
                "neg": {"rates": {"input": "-1", "output": "1"}},
                "exp": {"rates": {"input": "1e3", "output": "1"}},
                "dep": {"status": "deprecated", "rates": {"input": "1", "output": "1"}},
                "str": "x",
            }},
            "__proto__": {"models": {"evil": {"rates": {"input": "1", "output": "1"}}}},
            "not-models": {"models": 5},
        },
    });
    let converted = convert_catalog(&bad).unwrap();
    let kept: Vec<_> = converted.catalog.providers["x"].models.keys().collect();
    assert_eq!(kept, ["dep", "ok"]);
    assert_eq!(converted.catalog.providers.len(), 1);
    assert!(converted.list.iter().any(|m| m.id == "dep" && m.deprecated));
    assert!(converted.list.iter().all(|m| m.id != "evil"));

    assert_eq!(
        convert_catalog(&json!("x")).unwrap_err(),
        "not a model catalog: \"providers\" is missing"
    );
    for missing in [
        json!({"providers": {}}),
        json!({"providers": {}, "metadata": {"generatedAt": "soon"}}),
    ] {
        assert_eq!(
            convert_catalog(&missing).unwrap_err(),
            "not a model catalog: \"metadata.generatedAt\" is missing"
        );
    }
}

#[test]
fn the_guards_refuse_too_few_models_a_big_drop_and_an_implausible_price_move() {
    let moved = |input: &str| {
        catalog(
            400,
            &json!({"claude-new-1": {"rates": {"input": input, "output": "40"}}}),
        )
    };
    let refused = refusal(None, &catalog(50, &json!({}))).unwrap();
    assert!(
        refused.contains("lists only 51 models (minimum 300)"),
        "{refused}"
    );
    assert_eq!(refusal(None, &catalog(400, &json!({}))), None);
    assert_eq!(
        refusal(Some(&catalog(1000, &json!({}))), &catalog(400, &json!({}))).unwrap(),
        "the catalog dropped from 1001 to 401 models; kept the previous prices"
    );
    let big = refusal(Some(&catalog(400, &json!({}))), &moved("800")).unwrap();
    assert!(
        big.contains("moved by more than 10x for anthropic/claude-new-1"),
        "{big}"
    );
    assert!(
        refusal(Some(&catalog(400, &json!({}))), &moved("0.4"))
            .unwrap()
            .contains("moved by more than 10x")
    );
    assert_eq!(refusal(Some(&catalog(400, &json!({}))), &moved("9")), None);
    assert_eq!(
        refusal(Some(&catalog(400, &json!({}))), &catalog(380, &json!({}))),
        None
    );
}

#[test]
fn a_refusal_names_the_first_three_models_once_and_says_there_are_more() {
    let many = |factor: &str| {
        let extra: serde_json::Map<String, Value> = (0..5)
            .map(|i| {
                (
                    format!("m-{i}"),
                    json!({"rates": {"input": factor, "output": "2"}}),
                )
            })
            .collect();
        catalog(400, &Value::Object(extra))
    };
    let why = refusal(Some(&many("1")), &many("50")).unwrap();
    assert_eq!(
        why,
        "prices moved by more than 10x for anthropic/m-0, anthropic/m-1, anthropic/m-2 and more; \
         kept the previous prices"
    );
}

struct World {
    server: MockServer,
    dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    async fn answer(&self, template: ResponseTemplate) {
        self.server.reset().await;
        Mock::given(method("GET"))
            .and(path(URL_PATH))
            .respond_with(template)
            .mount(&self.server)
            .await;
    }

    fn gateway(&self, flags: &[&str]) -> bauherr_server::gateway::Gateway {
        let url = format!("{}{URL_PATH}", self.server.uri());
        let mut all = vec!["--prices-url", url.as_str()];
        all.extend_from_slice(flags);
        gateway(self.dir.path(), &all)
    }

    async fn calls(&self) -> usize {
        self.server.received_requests().await.unwrap().len()
    }

    fn base(&self) -> std::path::PathBuf {
        self.dir.path().join("catalogs/base-costs.json")
    }
}

fn json_answer(body: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn refresh(force: bool, now: &str) -> Refresh {
    Refresh {
        force,
        now: at(now),
    }
}

const NOW: &str = "2026-11-19T10:00:00Z";

#[sqlx::test]
async fn a_refresh_stores_the_catalog_whole_records_the_status_and_lists_the_file_in_the_gateway_config(
    pool: PgPool,
) {
    let world = World::new().await;
    std::fs::write(
        world.dir.path().join("config.yaml"),
        "config: {}\nllm: {models: []}\n",
    )
    .unwrap();
    Mock::given(method("GET"))
        .and(path(URL_PATH))
        .and(header("accept", "application/json"))
        .respond_with(json_answer(&source(400, &json!({}))))
        .mount(&world.server)
        .await;

    let status = world
        .gateway(&[])
        .refresh_prices(&pool, refresh(false, NOW))
        .await
        .unwrap()
        .unwrap();

    let host = world.server.address().to_string();
    assert_eq!(
        (
            status.source.as_str(),
            status.generated_at.as_deref(),
            status.models,
            status.error.is_none()
        ),
        (host.as_str(), Some("2026-11-10T00:00:00Z"), 401, true)
    );
    assert_eq!(
        (status.fetched_at.as_str(), status.version),
        ("2026-11-19T10:00:00.000Z", 1)
    );
    let stored: Catalog = serde_json::from_slice(&std::fs::read(world.base()).unwrap()).unwrap();
    assert_eq!(stored.metadata.generated_at, "2026-11-10T00:00:00Z");
    assert!(
        !world
            .dir
            .path()
            .join("catalogs/base-costs.json.tmp")
            .exists()
    );
    assert!(
        std::fs::read_to_string(world.dir.path().join("config.yaml"))
            .unwrap()
            .contains("base-costs.json")
    );
    assert_eq!(load_price_status(&pool).await.unwrap().unwrap().models, 401);
    let listed = load_model_list(&pool).await.unwrap();
    assert_eq!(
        listed.iter().find(|m| m.id == "claude-new-1").unwrap().name,
        "Claude New 1"
    );
    assert_eq!(listed.len(), 401);
}

#[sqlx::test]
async fn a_bad_answer_keeps_the_previous_file_and_reports_why_and_a_fresh_status_is_not_asked_again(
    pool: PgPool,
) {
    let world = World::new().await;
    world.answer(json_answer(&source(400, &json!({})))).await;
    let gateway = world.gateway(&[]);
    assert!(
        gateway
            .refresh_prices(&pool, refresh(false, NOW))
            .await
            .unwrap()
            .unwrap()
            .error
            .is_none()
    );
    let before = std::fs::read_to_string(world.base()).unwrap();

    world.answer(json_answer(&source(100, &json!({})))).await;
    let skipped = gateway
        .refresh_prices(&pool, refresh(false, "2026-11-19T20:00:00Z"))
        .await
        .unwrap()
        .unwrap();
    assert!(skipped.error.is_none());
    assert_eq!(
        world.calls().await,
        0,
        "a status under a day old is not asked again"
    );

    let bad = gateway
        .refresh_prices(&pool, refresh(true, "2026-11-19T20:00:00Z"))
        .await
        .unwrap()
        .unwrap();
    assert!(
        bad.error
            .as_ref()
            .unwrap()
            .message
            .contains("lists only 101 models")
    );
    assert_eq!(bad.error.as_ref().unwrap().at, "2026-11-19T20:00:00.000Z");
    assert_eq!(
        (
            bad.models,
            bad.generated_at.as_deref(),
            bad.fetched_at.as_str()
        ),
        (
            401,
            Some("2026-11-10T00:00:00Z"),
            "2026-11-19T10:00:00.000Z"
        )
    );
    assert_eq!(std::fs::read_to_string(world.base()).unwrap(), before);

    let failures = [
        (
            ResponseTemplate::new(200).set_body_string("<html>"),
            "the answer is not JSON".to_owned(),
        ),
        (
            ResponseTemplate::new(500),
            format!("{} answered HTTP 500", world.server.address()),
        ),
        (
            ResponseTemplate::new(302).insert_header("location", "/elsewhere"),
            format!("{} could not be reached", world.server.address()),
        ),
        (
            ResponseTemplate::new(200).set_body_string("x".repeat(5_000_001)),
            "the catalog is larger than 5 MB".to_owned(),
        ),
    ];
    for (template, message) in failures {
        world.answer(template).await;
        let failed = gateway
            .refresh_prices(&pool, refresh(true, NOW))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(failed.error.unwrap().message, message);
        assert_eq!(std::fs::read_to_string(world.base()).unwrap(), before);
    }
}

#[sqlx::test]
async fn after_a_failure_the_next_try_waits_an_hour_and_a_refresh_can_be_switched_off(
    pool: PgPool,
) {
    let world = World::new().await;
    world.answer(ResponseTemplate::new(500)).await;
    let gateway = world.gateway(&[]);
    let first = gateway
        .refresh_prices(&pool, refresh(false, "2026-11-19T10:00:00Z"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((first.fetched_at.as_str(), first.models), ("", 0));
    gateway
        .refresh_prices(&pool, refresh(false, "2026-11-19T10:59:00Z"))
        .await
        .unwrap();
    assert_eq!(world.calls().await, 1);
    gateway
        .refresh_prices(&pool, refresh(false, "2026-11-19T11:01:00Z"))
        .await
        .unwrap();
    assert_eq!(world.calls().await, 2);

    world.answer(json_answer(&source(400, &json!({})))).await;
    let off = world.gateway(&["--prices-refresh", "0"]);
    let kept = off
        .refresh_prices(&pool, refresh(true, "2026-11-20T10:00:00Z"))
        .await
        .unwrap();
    assert_eq!(kept.unwrap().error.unwrap().at, "2026-11-19T11:01:00.000Z");
    assert_eq!(world.calls().await, 0);
}

#[sqlx::test]
async fn the_first_refresh_is_compared_with_the_shipped_prices_for_the_models_in_use(pool: PgPool) {
    let world = World::new().await;
    std::fs::create_dir_all(world.dir.path().join("catalogs")).unwrap();
    let shipped = json!({
        "metadata": {"generatedAt": "2026-10-01T00:00:00Z"},
        "providers": {"anthropic": {"models": {
            "claude-haiku-5-5": {"rates": {"input": "1", "output": "5"}},
            "claude-sonnet-5-5": {"rates": {"input": "3", "output": "15"}},
            "claude-unused-1": {"rates": {"input": "1", "output": "1"}},
        }}},
    });
    std::fs::write(
        world.dir.path().join("catalogs/anthropic.json"),
        shipped.to_string(),
    )
    .unwrap();
    let id = workspace(&pool, "chg").await;
    sqlx::query("UPDATE workspaces SET model_by_tier = $1 WHERE id = $2")
        .bind(
            json!({"cheap": "anthropic/claude-haiku-5-5", "standard": "anthropic/claude-sonnet-5-5",
                     "strong": "anthropic/claude-opus-9[1m]"}),
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let archived = workspace(&pool, "gone").await;
    sqlx::query("UPDATE workspaces SET archived_at = now(), model_by_tier = $1 WHERE id = $2")
        .bind(json!({"cheap": "claude-unused-1", "standard": "claude-unused-1", "strong": "claude-unused-1"}))
        .bind(archived)
        .execute(&pool)
        .await
        .unwrap();
    let next = source(
        400,
        &json!({
            "claude-haiku-5-5": {"name": "Haiku", "rates": {"input": "0.1", "output": "0.5"}},
            "claude-sonnet-5-5": {"name": "Sonnet", "rates": {"input": "3", "output": "15"}},
            "claude-unused-1": {"name": "U", "rates": {"input": "2", "output": "2"}},
        }),
    );
    world.answer(json_answer(&next)).await;
    let gateway = world.gateway(&[]);

    let status = gateway
        .refresh_prices(&pool, refresh(true, NOW))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        serde_json::to_value(status.changed.as_ref().unwrap()).unwrap(),
        json!([{"model": "claude-haiku-5-5", "input": ["1", "0.1"], "output": ["5", "0.5"]}])
    );
    let stored: PriceStatus = load_price_status(&pool).await.unwrap().unwrap();
    assert_eq!(stored.changed.as_ref().map(Vec::len), Some(1));
    let again = gateway
        .refresh_prices(&pool, refresh(true, NOW))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        again.changed,
        Some(vec![]),
        "the second look compares with the file the first one stored"
    );
}

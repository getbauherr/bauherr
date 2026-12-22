#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use std::sync::Arc;

use api_settings_support::{Desk, StubReadiness, assert_error, assert_saved};
use async_trait::async_trait;
use axum::Extension;
use axum::body::Body;
use axum::http::Request;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use bauherr_core::readiness::{Change, CheckId};
use bauherr_server::engine::{Engine, Outside};
use common::ORIGIN_URL;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const NOT_IN_WORKSPACE: &str = "Not in this Workspace";

fn path(product: i64, tail: &str) -> String {
    format!("/api/settings/products/{product}/readiness/{tail}")
}

fn required_checks(names: &[&str]) -> Change {
    Change::RequiredChecks {
        names: names.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[sqlx::test]
async fn without_the_readiness_area_the_actions_say_so(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let product = desk.product("shop").await;
    for tail in ["fix", "check", "ticket"] {
        let state = desk
            .admin(&path(product, tail), json!({"check": "ci-runs"}))
            .await;
        assert_error(
            &state,
            "Readiness checks are not available on this instance yet.",
        );
    }
}

#[sqlx::test]
async fn a_fix_applies_the_proposed_setting_to_the_product(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    let port = StubReadiness::new(required_checks(&["lint", "build"]));
    let state = desk
        .post_with_readiness(
            &desk.admin_cookie,
            port,
            &path(product, "fix"),
            json!({"check": "required-checks"}),
        )
        .await;
    assert_saved(&state);
    let checks: Option<String> =
        sqlx::query_scalar("SELECT required_checks FROM products WHERE id = $1")
            .bind(product)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(checks.as_deref(), Some("lint, build"));
}

#[sqlx::test]
async fn a_fix_for_risk_areas_keeps_the_sets_that_exist(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    desk.admin(
        &format!("/api/settings/products/{product}/path-sets"),
        json!({"sets": "core: mine/**"}),
    )
    .await;
    let change = Change::RiskAreas {
        sets: serde_json::from_value(json!([
            {"name": "core", "paths": ["theirs/**"], "why": "x"},
            {"name": "db", "paths": ["migrations/**"], "why": "x"}
        ]))
        .unwrap(),
    };
    let state = desk
        .post_with_readiness(
            &desk.admin_cookie,
            StubReadiness::new(change),
            &path(product, "fix"),
            json!({"check": "risk-areas"}),
        )
        .await;
    assert_saved(&state);
    let (sets, areas): (Value, Value) =
        sqlx::query_as("SELECT path_sets, risk_areas FROM products WHERE id = $1")
            .bind(product)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sets, json!({"core": ["mine/**"], "db": ["migrations/**"]}));
    assert_eq!(areas, json!(["core", "db"]));
}

#[sqlx::test]
async fn a_fix_and_a_check_refuse_an_unknown_check_and_a_foreign_product(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let product = desk.product("shop").await;
    let port = || StubReadiness::new(required_checks(&["x"]));
    let unknown = desk
        .post_with_readiness(
            &desk.admin_cookie,
            port(),
            &path(product, "fix"),
            json!({"check": "nope"}),
        )
        .await;
    assert_error(&unknown, "Unknown readiness check: reload the page.");
    for tail in ["fix", "check"] {
        let foreign = desk
            .post_with_readiness(
                &desk.admin_cookie,
                port(),
                &path(999_999, tail),
                json!({"check": "ci-runs"}),
            )
            .await;
        assert_error(&foreign, NOT_IN_WORKSPACE);
    }
}

#[sqlx::test]
async fn a_check_lists_the_repositories_it_could_not_read(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let product = desk.product("shop").await;
    let ok = StubReadiness::new(required_checks(&[]));
    let state = desk
        .post_with_readiness(&desk.admin_cookie, ok, &path(product, "check"), json!({}))
        .await;
    assert_saved(&state);
    let failing = StubReadiness::failing(required_checks(&[]), &["acme/a: 404", "acme/b: down"]);
    let state = desk
        .post_with_readiness(
            &desk.admin_cookie,
            failing,
            &path(product, "check"),
            json!({}),
        )
        .await;
    assert_error(
        &state,
        "Could not read the repository: acme/a: 404; acme/b: down",
    );
}

#[sqlx::test]
async fn a_bauherr_opens_a_ticket_for_a_gap(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let product = desk.product("shop").await;
    let port = StubReadiness::new(required_checks(&[]));
    let state = desk
        .post_with_readiness(
            &desk.bauherr_cookie,
            port.clone(),
            &path(product, "ticket"),
            json!({"check": "agents-file"}),
        )
        .await;
    assert_saved(&state);
    assert_eq!(
        *port.opened.lock().unwrap(),
        [(product, CheckId::AgentsFile)]
    );
}

struct Nothing;

#[async_trait]
impl Outside for Nothing {}

#[sqlx::test]
async fn activating_a_product_with_the_engine_wired_still_saves(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    let product = desk.product("shop").await;
    let engine = Engine::new(&desk.app.state, None, Arc::new(Nothing));
    let router = desk.app.router().layer(Extension(engine));
    let send = |state: &str| {
        let request = Request::post(format!("/api/settings/products/{product}/state"))
            .header(ORIGIN, ORIGIN_URL)
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, &desk.admin_cookie)
            .body(Body::from(json!({"state": state}).to_string()))
            .unwrap();
        let router = router.clone();
        async move {
            common::Reply::of(router.oneshot(request).await.unwrap())
                .await
                .json()
        }
    };
    assert_saved(&send("observing").await);
    assert_saved(&send("active").await);
}

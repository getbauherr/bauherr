#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;

use axum::body::Body;
use axum::http::header::COOKIE;
use axum::http::{Request, StatusCode};
use bauherr_forge::fake::{Failure, Op};
use bauherr_forge::{ForgeError, ForgeRead};
use chrono::TimeDelta;
use common::{REPO, Reply, membership, product, workspace};
use readiness_support::Bench;
use serde_json::{Value, json};
use sqlx::PgPool;

struct Site {
    bench: Bench,
    admin: String,
    bauherr: String,
}

impl Site {
    async fn new(pool: PgPool) -> Self {
        let bench = Bench::new(pool).await;
        let admin = bench.app.session(bench.world.account).await;
        let (id, bauherr) = bench.app.signed_in("b@example.com", "bauherr").await;
        membership(&bench.app.pool, id, bench.world.workspace, "workspace").await;
        Self {
            bench,
            admin,
            bauherr,
        }
    }

    fn path(&self, tail: &str) -> String {
        format!("/api/settings/products/{}{tail}", self.bench.world.product)
    }

    async fn read(&self, cookie: &str, path: &str) -> Reply {
        let request = Request::get(path)
            .header(COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        self.bench.app.send(request).await
    }

    async fn post(&self, cookie: &str, tail: &str, body: Value) -> Value {
        let reply = self
            .bench
            .app
            .post_as(cookie, &self.path(tail), &body)
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{tail}: {}", reply.text());
        reply.json()
    }

    async fn issues(&self) -> usize {
        let forge = &self.bench.app.forge;
        forge.list_open_issues(REPO).await.unwrap().len()
    }
}

#[sqlx::test]
async fn the_product_page_holds_settings_readiness_alerts_and_for_an_admin_the_danger_zone(
    pool: PgPool,
) {
    let site = Site::new(pool).await;
    let world = site.bench.world;
    site.bench
        .sql("UPDATE ticket_sources SET required_check_names = '[\"ci\", \"lint\"]'")
        .await;
    let page = site.read(&site.admin, &site.path("")).await.json();
    assert_eq!(page["product"]["id"], world.product);
    assert!(
        page["readiness"]["items"]
            .as_array()
            .is_some_and(|i| !i.is_empty())
    );
    assert_eq!(
        page["connections"],
        json!([{"id": world.connection, "name": "github"}])
    );
    assert_eq!(
        page["alerts"],
        json!({"enabled": false, "hasSecret": false})
    );
    assert_eq!(page["forgeChecks"], json!(["ci", "lint"]));
    assert_eq!(page["danger"]["tickets"], 0);
    assert!(
        page["danger"]["blocked"]
            .as_str()
            .is_some_and(|b| !b.is_empty())
    );

    let secret = site.post(&site.admin, "/alerts/secret", json!({})).await;
    let secret = secret["notice"].as_str().unwrap().to_owned();
    assert_eq!(secret.len(), 64);
    let reply = site.read(&site.bauherr, &site.path("")).await;
    assert!(!reply.text().contains(&secret));
    let page = reply.json();
    assert_eq!(page["danger"], Value::Null);
    assert_eq!(page["alerts"]["hasSecret"], true);
}

#[sqlx::test]
async fn the_connect_page_holds_the_product_and_its_first_look(pool: PgPool) {
    let site = Site::new(pool).await;
    let view = site
        .read(&site.bauherr, &site.path("/connect"))
        .await
        .json();
    assert_eq!(view["product"]["id"], site.bench.world.product);
    assert_eq!(view["look"]["repository"]["repositories"][0]["repo"], REPO);
    assert_eq!(view["look"]["issues"]["open"], 0);
}

#[sqlx::test]
async fn both_pages_are_an_empty_404_for_a_product_of_another_workspace(pool: PgPool) {
    let site = Site::new(pool).await;
    let pool = &site.bench.app.pool;
    let other = workspace(pool, "beta").await;
    let foreign = product(pool, other, "far").await;
    let (_, nowhere) = site.bench.app.signed_in("n@example.com", "bauherr").await;
    for tail in ["", "/connect"] {
        for (who, path) in [
            (
                &site.admin,
                format!("/api/settings/products/{foreign}{tail}"),
            ),
            (&site.bauherr, format!("/api/settings/products/x{tail}")),
            (&nowhere, site.path(tail)),
        ] {
            let reply = site.read(who, &path).await;
            assert_eq!(
                (reply.status, reply.text().as_str()),
                (StatusCode::NOT_FOUND, ""),
                "{path}"
            );
        }
    }
}

#[sqlx::test]
async fn a_fix_applies_the_proposed_setting_and_is_refused_once_the_gap_is_gone(pool: PgPool) {
    let site = Site::new(pool).await;
    site.bench
        .sql("UPDATE products SET required_checks = NULL")
        .await;
    let pull = site.bench.pull(1, "s1", TimeDelta::hours(1)).await;
    site.bench.check_run(pull, "s1").await;
    let body = json!({"check": "required-checks"});
    let fixed = site.post(&site.admin, "/readiness/fix", body.clone()).await;
    assert_eq!(fixed, json!({"saved": true}));
    let checks: Option<String> = sqlx::query_scalar("SELECT required_checks FROM products")
        .fetch_one(&site.bench.app.pool)
        .await
        .unwrap();
    assert_eq!(checks.as_deref(), Some("ci"));
    let again = site.post(&site.admin, "/readiness/fix", body).await;
    assert_eq!(
        again,
        json!({"error": "This gap is gone or has no proposal any more: reload the page."})
    );
    for tail in ["/readiness/fix", "/readiness/ticket"] {
        let unknown = site.post(&site.admin, tail, json!({"check": "nope"})).await;
        assert_eq!(
            unknown,
            json!({"error": "Unknown readiness check: reload the page."})
        );
    }
}

#[sqlx::test]
async fn a_check_reads_the_repository_suggests_risk_areas_and_names_what_it_could_not_read(
    pool: PgPool,
) {
    let site = Site::new(pool).await;
    let world = site.bench.world;
    site.bench
        .app
        .forge
        .commit(REPO, "main", "src/auth/login.rs", "x")
        .unwrap();
    let checked = site.post(&site.admin, "/readiness/check", json!({})).await;
    assert_eq!(checked, json!({"saved": true}));
    let suggested: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM instance_state WHERE key = $1)")
            .bind(format!("risk-suggestions:{}", world.source))
            .fetch_one(&site.bench.app.pool)
            .await
            .unwrap();
    assert!(suggested);

    site.bench.app.forge.fail(Failure {
        op: Op::GetRepository,
        error: ForgeError::Rejected {
            message: "forge denied".to_owned(),
            status: 403,
        },
        repo: None,
        number: None,
        times: Some(1),
        after_effect: false,
    });
    let failed = site.post(&site.admin, "/readiness/check", json!({})).await;
    let error = failed["error"].as_str().unwrap();
    assert!(
        error.starts_with(&format!("Could not read the repository: {REPO}: ")),
        "{error}"
    );
}

#[sqlx::test]
async fn a_bauherr_opens_one_ticket_for_a_gap(pool: PgPool) {
    let site = Site::new(pool).await;
    site.bench
        .sql(
            "UPDATE ticket_sources SET facts_at = now(), has_agents_file = false, \
             issue_form_count = 2, branch_protected = 'yes'",
        )
        .await;
    let ticket = async |check: &str| {
        site.post(&site.bauherr, "/readiness/ticket", json!({"check": check}))
            .await
    };
    assert_eq!(ticket("agents-file").await, json!({"saved": true}));
    let issues = site.bench.app.forge.list_open_issues(REPO).await.unwrap();
    assert_eq!(issues.len(), 1);
    let number = issues[0].number;
    assert_eq!(
        ticket("agents-file").await,
        json!({"error": format!("Ticket #{number} is open for this gap: wait for it.")})
    );
    assert_eq!(
        ticket("issue-forms").await,
        json!({"error": "This gap is gone or cannot become a ticket: reload the page."})
    );
    assert_eq!(site.issues().await, 1);
}

#[sqlx::test]
async fn an_observing_product_opens_no_ticket_and_is_told_to_switch_on(pool: PgPool) {
    let site = Site::new(pool).await;
    site.bench
        .sql("UPDATE ticket_sources SET facts_at = now(), has_agents_file = false")
        .await;
    site.bench
        .sql("UPDATE products SET state = 'observing'")
        .await;
    let body = json!({"check": "agents-file"});
    let refused = site.post(&site.bauherr, "/readiness/ticket", body).await;
    let error = refused["error"].as_str().unwrap();
    assert!(
        error.ends_with("Switch the Product on in its settings, then try again."),
        "{error}"
    );
    assert_eq!(site.issues().await, 0);
}

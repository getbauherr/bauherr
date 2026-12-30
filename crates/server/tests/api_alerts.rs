#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::http::header::{AUTHORIZATION, RETRY_AFTER};
use bauherr_server::alerts::{ALERTS_PER_MINUTE, MAX_ALERT_BYTES};
use bauherr_server::secrets::seal;
use common::{REPO, Reply, TestApp, World, product};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const SECRET: &str = "alert-secret-1";

struct Rig {
    app: TestApp,
    /// One router for the whole test: the limits live in it.
    router: Router,
    world: World,
}

impl Rig {
    async fn new(pool: PgPool) -> Self {
        let app = TestApp::new(pool);
        let world = World::seed(&app.pool, "alpha").await;
        let router = app.router();
        let rig = Self { app, router, world };
        rig.intake(world.product).await;
        rig
    }

    async fn intake(&self, product: i64) {
        sqlx::query(
            "UPDATE products SET incident_intake = true, incident_secret = $2 WHERE id = $1",
        )
        .bind(product)
        .bind(seal(&self.app.state.keys, SECRET).unwrap())
        .execute(&self.app.pool)
        .await
        .unwrap();
    }

    /// As a sender posts: no Origin, no content type, no session.
    async fn post(&self, product: &str, secret: &str, body: String) -> Reply {
        let request = Request::post(format!("/api/alerts/{product}"))
            .header(AUTHORIZATION, format!("Bearer {secret}"))
            .body(Body::from(body))
            .unwrap();
        Reply::of(self.router.clone().oneshot(request).await.unwrap()).await
    }

    async fn alert(&self, body: &Value) -> Reply {
        let product = self.world.product.to_string();
        self.post(&product, SECRET, body.to_string()).await
    }
}

fn down() -> Value {
    json!({ "title": "Checkout is down", "fingerprint": "checkout" })
}

#[sqlx::test]
async fn an_alert_with_the_secret_opens_a_ticket(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let reply = rig.alert(&down()).await;
    assert_eq!(reply.status, 202, "{}", reply.text());
    assert_eq!(
        reply.json(),
        json!({ "opened": 1, "commented": 0, "ignored": 0 })
    );
    assert_eq!(rig.app.forge.issues(REPO).len(), 1);
}

#[sqlx::test]
async fn a_wrong_secret_or_product_is_an_empty_404(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let product = rig.world.product.to_string();
    for (product, secret) in [
        (product.as_str(), "nope"),
        ("999", SECRET),
        ("x", SECRET),
        ("-1", SECRET),
    ] {
        let reply = rig.post(product, secret, down().to_string()).await;
        assert_eq!((reply.status.as_u16(), reply.text()), (404, String::new()));
    }
    assert_eq!(rig.app.forge.issues(REPO).len(), 0);
}

#[sqlx::test]
async fn a_bad_or_oversized_body_is_refused(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let product = rig.world.product.to_string();
    let reply = rig.post(&product, SECRET, "{not json".to_owned()).await;
    assert_eq!(reply.status, 400);
    assert_eq!(
        reply.json()["error"],
        "Send Grafana or Alertmanager JSON, or {title, fingerprint}."
    );
    let reply = rig
        .post(&product, SECRET, "a".repeat(MAX_ALERT_BYTES + 1))
        .await;
    assert_eq!((reply.status.as_u16(), reply.text()), (413, String::new()));
}

#[sqlx::test]
async fn each_product_has_its_own_minute(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let other = product(&rig.app.pool, rig.world.workspace, "q").await;
    rig.intake(other).await;
    for _ in 0..ALERTS_PER_MINUTE {
        assert_eq!(rig.alert(&json!({})).await.status, 400);
    }
    let reply = rig.alert(&down()).await;
    assert_eq!(reply.status, 429);
    assert_eq!(reply.headers[RETRY_AFTER], "60");
    let reply = rig.post(&other.to_string(), SECRET, "{}".to_owned()).await;
    assert_eq!(reply.status, 400);
}

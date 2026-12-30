#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::Request;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use common::{ORIGIN_URL, TestApp, World, membership};
use serde_json::{Value, json};
use sqlx::PgPool;

const PAGE: &str = "/api/memory";
const SAVE: &str = "/api/memory/document";

struct Rig {
    app: TestApp,
    world: World,
    bauherr: String,
}

impl Rig {
    async fn new(pool: PgPool) -> Self {
        let app = TestApp::new(pool);
        let world = World::seed(&app.pool, "alpha").await;
        let (id, bauherr) = app.signed_in("b@example.com", "bauherr").await;
        membership(&app.pool, id, world.workspace, "workspace").await;
        Self {
            app,
            world,
            bauherr,
        }
    }

    async fn save(&self, cookie: &str, body: Value) -> Value {
        let reply = self.app.post_as(cookie, SAVE, &body).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        reply.json()
    }
}

#[sqlx::test]
async fn a_document_is_saved_and_shown(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let product = rig.world.product;
    let body = json!({ "scope": "product", "product": product, "body": "one" });
    assert_eq!(rig.save(&rig.bauherr, body).await, json!({}));
    let path = format!("{PAGE}?product={product}");
    let view = rig.app.get_as(&rig.bauherr, &path).await;
    assert_eq!(view.status, 200, "{}", view.text());
    assert_eq!(view.json()["body"], "one");
    assert_eq!(view.json()["versions"][0]["authorEmail"], "b@example.com");
}

#[sqlx::test]
async fn saving_answers_the_sentence_of_its_refusal(pool: PgPool) {
    let rig = Rig::new(pool).await;
    for body in [
        json!({}),
        json!({ "scope": "galaxy", "body": "x" }),
        json!({ "scope": "product", "body": "x" }),
    ] {
        let answer = rig.save(&rig.bauherr, body).await;
        assert_eq!(answer["error"], "Pick a document to save.");
    }
    let factory = json!({ "scope": "factory", "body": "x" });
    let refused = rig.save(&rig.bauherr, factory.clone()).await;
    let text = refused["error"].as_str().unwrap();
    assert!(text.ends_with("may not change the factory document: ask an Admin."));
    let (_, admin) = rig.app.signed_in("a@example.com", "admin").await;
    assert_eq!(rig.save(&admin, factory).await, json!({}));
}

#[sqlx::test]
async fn memory_is_for_a_bauherr_with_a_workspace_over_the_same_origin(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let body = json!({ "scope": "workspace", "body": "x" });
    let (_, owner) = rig.app.signed_in("po@example.com", "product-owner").await;
    let (_, nowhere) = rig.app.signed_in("n@example.com", "bauherr").await;
    assert_eq!(rig.app.get(PAGE).await.status, 401);
    assert_eq!(rig.app.post(SAVE, &body).await.status, 401);
    for cookie in [&owner, &nowhere] {
        assert_eq!(rig.app.get_as(cookie, PAGE).await.status, 404);
        assert_eq!(rig.app.post_as(cookie, SAVE, &body).await.status, 404);
    }
    for (origin, content_type, status) in [
        ("https://evil.example", "application/json", 404),
        (ORIGIN_URL, "text/plain", 415),
    ] {
        let request = Request::post(SAVE)
            .header(ORIGIN, origin)
            .header(CONTENT_TYPE, content_type)
            .header(COOKIE, &rig.bauherr)
            .body(Body::from(body.to_string()))
            .unwrap();
        assert_eq!(rig.app.send(request).await.status, status);
    }
}

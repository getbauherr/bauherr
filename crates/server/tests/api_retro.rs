#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod retro_support;
mod writer_support;

use axum::body::Body;
use axum::http::Request;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use common::{ORIGIN_URL, Reply, assignment, membership, workspace};
use retro_support::{FACTORY_REPO, Model, Rig};
use serde_json::{Value, json};
use sqlx::PgPool;

struct Page {
    rig: Rig,
    bauherr: String,
    admin: String,
}

impl Page {
    async fn new(pool: PgPool) -> Self {
        let mut rig = Rig::new(pool, Model::Fake).await;
        rig.app.state = rig.state.clone();
        let (id, bauherr) = rig.app.signed_in("b@example.com", "bauherr").await;
        membership(rig.pool(), id, rig.workspace(), "workspace").await;
        let (_, admin) = rig.app.signed_in("a@example.com", "admin").await;
        Self {
            rig,
            bauherr,
            admin,
        }
    }

    async fn get(&self, path: &str) -> Reply {
        self.rig.app.get_as(&self.bauherr, path).await
    }

    async fn post(&self, path: &str, body: Value) -> Reply {
        self.rig.app.post_as(&self.bauherr, path, &body).await
    }

    async fn ok(&self, path: &str, body: Value) -> Value {
        let reply = self.post(path, body).await;
        assert_eq!(reply.status, 200, "{path}: {}", reply.text());
        reply.json()
    }

    fn form(&self) -> Value {
        json!({ "product": self.rig.world.product.to_string(), "range": "dates",
                "from": "2026-11-09", "to": "2026-11-19", "tag": "", "since": "" })
    }
}

#[sqlx::test]
async fn a_retro_runs_from_the_start_form_to_the_applied_outcome(pool: PgPool) {
    let page = Page::new(pool).await;
    let asked = format!("/api/retros/start?product={}", page.rig.world.product);
    let start = page.get(&asked).await;
    assert_eq!(start.status, 200, "{}", start.text());
    assert_eq!(start.json()["product"]["id"], page.rig.world.product);

    assert_eq!(page.ok("/api/retros", json!({})).await, json!({}));
    let id = page.ok("/api/retros", page.form()).await["id"]
        .as_i64()
        .unwrap();
    let base = format!("/api/retros/{id}");

    let early = page.post(&format!("{base}/apply"), json!({})).await;
    assert_eq!((early.status.as_u16(), early.text()), (404, String::new()));

    assert_eq!(
        page.ok(&format!("{base}/opening"), json!({})).await,
        json!({})
    );
    let view = page.get(&base).await;
    assert_eq!(view.status, 200, "{}", view.text());
    assert!(view.json()["opening"].is_object());

    let empty = page
        .ok(&format!("{base}/messages"), json!({ "text": " " }))
        .await;
    assert_eq!(empty["error"], "Write an answer first.");
    let said = page
        .ok(
            &format!("{base}/messages"),
            json!({ "text": "Questions repeat" }),
        )
        .await;
    assert_eq!(said, json!({}));
    let unknown = page
        .ok(&format!("{base}/accept"), json!({ "id": "p9" }))
        .await;
    assert_eq!(unknown["error"], "This proposal does not exist.");
    assert_eq!(
        page.ok(&format!("{base}/accept"), json!({ "id": "p1" }))
            .await,
        json!({})
    );
    assert_eq!(
        page.ok(&format!("{base}/outcome"), json!({})).await,
        json!({})
    );
    let shown = page.get(&format!("{base}/outcome")).await;
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.json()["repos"]["factory"], FACTORY_REPO);
    let documents = shown.json()["outcome"]["documents"].clone();
    let ids: Vec<String> = documents
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|document| document["changes"].as_array().unwrap())
        .map(|change| change["id"].as_str().unwrap().to_owned())
        .collect();

    let undecided = page.ok(&format!("{base}/apply"), json!({})).await;
    assert_eq!(undecided["error"], "Keep or discard every change first.");

    let edit = format!("{base}/outcome/changes/edit");
    let blank = page.ok(&edit, json!({ "id": ids[0], "add": "" })).await;
    assert_eq!(
        blank["error"],
        "A change cannot be empty: discard it instead."
    );
    let edited = page
        .ok(&edit, json!({ "id": ids[0], "add": "- Edited." }))
        .await;
    assert!(edited["outcome"].is_object(), "{edited}");
    for change in &ids {
        let body = json!({ "id": change, "value": "keep" });
        let kept = page
            .ok(&format!("{base}/outcome/changes/decide"), body)
            .await;
        assert!(kept["outcome"].is_object(), "{kept}");
    }
    let tickets = shown.json()["outcome"]["tickets"].clone();
    for ticket in tickets.as_array().unwrap() {
        let body = json!({ "id": ticket["id"], "value": "discard" });
        page.ok(&format!("{base}/outcome/tickets/decide"), body)
            .await;
    }
    let applied = page.ok(&format!("{base}/apply"), json!({})).await;
    assert!(applied["outcome"].is_object(), "{applied}");
    let again = page.ok(&format!("{base}/outcome"), json!({})).await;
    assert_eq!(again["error"], "This Retro is already applied.");
}

#[sqlx::test]
async fn a_range_without_a_repository_answers_the_sentence(pool: PgPool) {
    let page = Page::new(pool).await;
    let other = common::product(page.rig.pool(), page.rig.workspace(), "bare").await;
    let mut form = page.form();
    form["product"] = json!(other.to_string());
    form["range"] = json!("tag");
    form["tag"] = json!("v1.0.0");
    let refused = page.ok("/api/retros", form).await;
    let expected =
        format!("Product {other} has no repository in this Workspace: connect one first.");
    assert_eq!(refused["error"], expected.as_str());
}

const READS: [&str; 3] = [
    "/api/retros/start",
    "/api/retros/{id}",
    "/api/retros/{id}/outcome",
];

const WRITES: [&str; 9] = [
    "/api/retros",
    "/api/retros/{id}/opening",
    "/api/retros/{id}/messages",
    "/api/retros/{id}/accept",
    "/api/retros/{id}/outcome",
    "/api/retros/{id}/outcome/changes/decide",
    "/api/retros/{id}/outcome/changes/edit",
    "/api/retros/{id}/outcome/tickets/decide",
    "/api/retros/{id}/apply",
];

#[sqlx::test]
async fn only_a_bauherr_of_the_retros_workspace_reaches_it(pool: PgPool) {
    let page = Page::new(pool).await;
    let id = page.ok("/api/retros", page.form()).await["id"]
        .as_i64()
        .unwrap();
    let pool = page.rig.pool();
    workspace(pool, "beta").await;
    let (owner_id, owner) = page
        .rig
        .app
        .signed_in("po@example.com", "product-owner")
        .await;
    membership(pool, owner_id, page.rig.workspace(), "products").await;
    assignment(pool, owner_id, page.rig.workspace(), page.rig.world.product).await;
    let elsewhere = format!("{}; bauherr-ws=beta", page.admin);
    let body = json!({ "id": "p1", "value": "keep", "add": "x", "text": "x" });

    let at = |path: &str| path.replace("{id}", &id.to_string());
    let app = &page.rig.app;
    for path in READS.map(at) {
        assert_eq!(app.get(&path).await.status, 401, "{path}");
        let reply = app.get_as(&owner, &path).await;
        assert_eq!((reply.status.as_u16(), reply.text()), (404, String::new()));
    }
    for path in WRITES.map(at) {
        assert_eq!(app.post(&path, &body).await.status, 401, "{path}");
        let reply = app.post_as(&owner, &path, &body).await;
        assert_eq!((reply.status.as_u16(), reply.text()), (404, String::new()));
    }
    // An Admin whose current Workspace is another one does not find the Retro.
    let of_retro = |path: &&str| path.contains("{id}") && !path.ends_with("/apply");
    for path in READS.iter().filter(|path| of_retro(path)) {
        assert_eq!(
            app.get_as(&elsewhere, &at(path)).await.status,
            404,
            "{path}"
        );
    }
    for path in WRITES.iter().filter(|path| of_retro(path)) {
        let reply = app.post_as(&elsewhere, &at(path), &body).await;
        assert_eq!(reply.status, 404, "{path}: {}", reply.text());
    }
    for path in ["/api/retros/x", "/api/retros/999"] {
        assert_eq!(page.get(path).await.status, 404);
    }

    for path in WRITES.map(at) {
        for (origin, content_type, status) in [
            ("https://evil.example", "application/json", 404),
            (ORIGIN_URL, "text/plain", 415),
        ] {
            let request = Request::post(&path)
                .header(ORIGIN, origin)
                .header(CONTENT_TYPE, content_type)
                .header(COOKIE, &page.bauherr)
                .body(Body::from("{}"))
                .unwrap();
            assert_eq!(app.send(request).await.status, status, "{path}");
        }
    }
}

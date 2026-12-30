#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;
mod releases_support;
mod writer_support;

use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use axum::http::{Request, StatusCode};
use bauherr_forge::DeploymentState;
use common::{ORIGIN_URL, Reply, account, membership, product, workspace};
use releases_support::{Rig, VERSION};
use serde_json::{Value, json};
use sqlx::PgPool;

const WRITES: [&str; 6] = [
    "notes/write",
    "notes/edit",
    "notes/add",
    "notes/remove",
    "start",
    "answer",
];

/// A body that fits every write of the page.
fn any_body() -> Value {
    json!({
        "item": "none", "title": "", "text": "Text", "area": "Area", "kind": "fixed",
        "version": VERSION, "run": "1", "option": "check-again",
    })
}

async fn bauherr(rig: &Rig) -> String {
    let (id, cookie) = rig.app.signed_in("b@example.com", "bauherr").await;
    membership(&rig.app.pool, id, rig.world.workspace, "workspace").await;
    cookie
}

fn path(rig: &Rig, tail: &str) -> String {
    format!("/api/releases/{}/{tail}", rig.world.product)
}

async fn read(rig: &Rig, cookie: &str, path: &str) -> Reply {
    let request = Request::get(path)
        .header(COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    rig.app.send(request).await
}

/// The answer of a write that was not refused at the door.
async fn write(rig: &Rig, cookie: &str, tail: &str, body: Value) -> Value {
    let reply = rig.app.post_as(cookie, &path(rig, tail), &body).await;
    assert_eq!(reply.status, StatusCode::OK, "{tail}: {}", reply.text());
    reply.json()
}

fn assert_empty_404(reply: &Reply, case: &str) {
    assert_eq!(
        (reply.status, reply.text().as_str()),
        (StatusCode::NOT_FOUND, ""),
        "{case}"
    );
}

#[sqlx::test]
async fn the_page_shows_the_product_with_its_release_control(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let cookie = bauherr(&rig).await;
    for query in ["", "?product=999999", "?product=x"] {
        let reply = read(&rig, &cookie, &format!("/api/releases{query}")).await;
        assert_eq!(reply.status, StatusCode::OK, "{query}");
        let page = reply.json();
        assert_eq!(page["view"]["product"]["id"], rig.world.product, "{query}");
        assert_eq!(page["panel"]["changes"], 2, "{query}");
    }
    let (_, nowhere) = rig.app.signed_in("n@example.com", "bauherr").await;
    assert_empty_404(&read(&rig, &nowhere, "/api/releases").await, "no Workspace");
}

#[sqlx::test]
async fn the_notes_are_written_edited_added_and_removed(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let cookie = bauherr(&rig).await;
    assert_eq!(
        write(&rig, &cookie, "notes/write", json!({})).await,
        json!({})
    );
    assert_eq!(rig.app.llm.calls().len(), 1);
    let first = rig.page().await.notes.unwrap().items[0].id.clone();
    let edit = json!({"item": first, "title": "T", "text": "Yours.", "area": "A"});
    assert_eq!(write(&rig, &cookie, "notes/edit", edit).await, json!({}));
    let add = json!({"kind": "fixed", "title": "", "text": "Added.", "area": "A"});
    assert_eq!(write(&rig, &cookie, "notes/add", add).await, json!({}));
    let remove = json!({"item": first});
    assert_eq!(
        write(&rig, &cookie, "notes/remove", remove).await,
        json!({})
    );
    let items = rig.page().await.notes.unwrap().items;
    assert_eq!(items.len(), 3);
    assert_eq!(
        (items[0].text.as_str(), items[0].edited, items[0].removed),
        ("Yours.", true, true)
    );
    assert_eq!((items[2].text.as_str(), items[2].added), ("Added.", true));
}

#[sqlx::test]
async fn a_start_releases_or_answers_why_not_and_a_failed_run_takes_an_answer(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let cookie = bauherr(&rig).await;
    let refused = write(&rig, &cookie, "start", json!({"version": "v0.6.0"})).await;
    assert_eq!(
        refused,
        json!({"error": "v0.6.0 is already used or is not a version number such as v1.2.3."})
    );
    rig.assert_nothing_written().await;
    let started = write(&rig, &cookie, "start", json!({"version": VERSION})).await;
    assert_eq!(started, json!({}));
    let body: String = sqlx::query_scalar("SELECT body FROM product_releases")
        .fetch_one(&rig.app.pool)
        .await
        .unwrap();
    let link = format!("{ORIGIN_URL}/releases?product={}#notes", rig.world.product);
    assert!(body.contains(&link), "{body}");
    let second = write(&rig, &cookie, "start", json!({"version": "v0.7.1"})).await;
    assert_eq!(second["error"], "Releasing v0.7.0 is not finished yet.");

    let run = rig.panel().await.run.unwrap().id;
    rig.deployed(DeploymentState::Failure);
    rig.advance(run).await;
    let answer = json!({"run": run.to_string(), "option": "release-fixed-later"});
    assert_eq!(write(&rig, &cookie, "answer", answer).await, json!({}));
    assert_eq!(rig.panel().await.run, None);
}

#[sqlx::test]
async fn a_start_on_an_observing_product_answers_bad_gateway(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let cookie = bauherr(&rig).await;
    sqlx::query("UPDATE products SET state = 'observing'")
        .execute(&rig.app.pool)
        .await
        .unwrap();
    let body = json!({"version": VERSION});
    let reply = rig.app.post_as(&cookie, &path(&rig, "start"), &body).await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert!(
        reply.json()["error"]
            .as_str()
            .unwrap()
            .contains("observing")
    );
}

#[sqlx::test]
async fn a_write_needs_a_bauherr_of_the_workspace_of_the_product(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let pool = &rig.app.pool;
    let cookie = bauherr(&rig).await;
    let other = workspace(pool, "beta").await;
    let foreign = product(pool, other, "far").await;
    let (owner, po) = rig.app.signed_in("po@example.com", "product-owner").await;
    membership(pool, owner, rig.world.workspace, "workspace").await;
    let stranger = account(pool, "s@example.com", "bauherr").await;
    membership(pool, stranger, other, "workspace").await;
    let stranger = rig.app.session(stranger).await;
    for tail in WRITES {
        let foreign = format!("/api/releases/{foreign}/{tail}");
        for (who, target) in [
            (&cookie, foreign),
            (&cookie, format!("/api/releases/0/{tail}")),
            (&cookie, format!("/api/releases/x/{tail}")),
            (&po, path(&rig, tail)),
            (&stranger, path(&rig, tail)),
        ] {
            let reply = rig.app.post_as(who, &target, &any_body()).await;
            assert_empty_404(&reply, &target);
        }
    }
    for tail in &WRITES[1..] {
        let reply = rig
            .app
            .post_as(&cookie, &path(&rig, tail), &json!({}))
            .await;
        assert_empty_404(&reply, tail);
    }
    rig.assert_nothing_written().await;
}

#[sqlx::test]
async fn a_write_from_another_origin_or_of_another_type_is_refused(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let cookie = bauherr(&rig).await;
    for tail in WRITES {
        for (origin, content_type, status) in [
            (
                "https://evil.example",
                "application/json",
                StatusCode::NOT_FOUND,
            ),
            (ORIGIN_URL, "text/plain", StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ] {
            let request = Request::post(path(&rig, tail))
                .header(ORIGIN, origin)
                .header(CONTENT_TYPE, content_type)
                .header(COOKIE, &cookie)
                .body(Body::from(any_body().to_string()))
                .unwrap();
            assert_eq!(rig.app.send(request).await.status, status, "{tail}");
        }
    }
    rig.assert_nothing_written().await;
}

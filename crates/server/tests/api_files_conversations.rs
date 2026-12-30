#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::Request;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use bauherr_core::requests::comments_title;
use bauherr_server::conversations::store::create_conversation;
use common::{
    NOW, NewRecord, ORIGIN_URL, Reply, TestApp, World, account, assignment, at, membership, record,
};
use serde_json::{Value, json};
use sqlx::PgPool;

const PNG: [u8; 12] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 1, 1, 1];

struct Setup {
    app: TestApp,
    world: World,
    admin: String,
    owner: String,
    record: i64,
    /// The comment conversation of `record`, and another one the Product owner may not use.
    request: i64,
    other: i64,
}

async fn setup(pool: PgPool) -> Setup {
    let app = TestApp::new(pool);
    let world = World::seed(&app.pool, "alpha").await;
    let admin = app.session(world.account).await;
    let po = account(&app.pool, "po@example.com", "product-owner").await;
    membership(&app.pool, po, world.workspace, "products").await;
    assignment(&app.pool, po, world.workspace, world.product).await;
    let owner = app.session(po).await;
    let new = NewRecord {
        number: 1,
        stage: "build",
        waiting_on: "agents",
        data: json!({}),
        events: &[],
    };
    let record = record(&app.pool, &world, at(NOW), new).await;
    let title = comments_title(record);
    let request = create_conversation(&app.pool, world.workspace, &title, Some(record))
        .await
        .unwrap();
    let other = create_conversation(&app.pool, world.workspace, "Chat", None)
        .await
        .unwrap();
    Setup {
        app,
        world,
        admin,
        owner,
        record,
        request,
        other,
    }
}

impl Setup {
    async fn post(&self, cookie: &str, path: &str, body: Value) -> Reply {
        self.app.post_as(cookie, path, &body).await
    }

    async fn upload(&self, cookie: &str, id: i64, content_type: &str, bytes: Vec<u8>) -> Reply {
        let request = Request::post(format!("/api/conversations/{id}/files"))
            .header(ORIGIN, ORIGIN_URL)
            .header(COOKIE, cookie)
            .header(CONTENT_TYPE, content_type)
            .header("x-file-name", "a%20note.txt")
            .body(Body::from(bytes))
            .unwrap();
        self.app.send(request).await
    }
}

fn said(reply: &Reply, status: u16, sentence: &str) {
    assert_eq!(
        (reply.status.as_u16(), reply.json()),
        (status, json!({ "error": sentence }))
    );
}

#[sqlx::test]
async fn a_conversation_is_made_in_a_workspace_the_person_works_in(pool: PgPool) {
    let s = setup(pool).await;
    let elsewhere = common::workspace(&s.app.pool, "zulu").await;
    let bauherr = account(&s.app.pool, "b@example.com", "bauherr").await;
    membership(&s.app.pool, bauherr, s.world.workspace, "workspace").await;
    let bauherr = s.app.session(bauherr).await;

    let body = json!({ "title": " Plan ", "recordId": s.record });
    let made = s.post(&bauherr, "/api/conversations", body).await;
    assert_eq!(made.status, 201);
    let title: String = sqlx::query_scalar("SELECT title FROM conversations WHERE id = $1")
        .bind(made.json()["id"].as_i64().unwrap())
        .fetch_one(&s.app.pool)
        .await
        .unwrap();
    assert_eq!(title, "Plan");

    for body in [
        json!({ "title": "  " }),
        json!({ "title": "x".repeat(201) }),
        json!({ "title": "t", "recordId": 0 }),
        json!({}),
    ] {
        said(
            &s.post(&bauherr, "/api/conversations", body).await,
            400,
            "Send a title.",
        );
    }
    for body in [
        json!({ "title": "t", "workspace": elsewhere }),
        json!({ "title": "t", "recordId": 999 }),
    ] {
        assert_eq!(
            s.post(&bauherr, "/api/conversations", body).await.status,
            404
        );
    }
    let body = json!({ "title": "t" });
    assert_eq!(
        s.post(&s.owner, "/api/conversations", body).await.status,
        404
    );
}

#[sqlx::test]
async fn a_message_claims_its_files_or_is_not_stored(pool: PgPool) {
    let s = setup(pool).await;
    let path = format!("/api/conversations/{}", s.other);
    let file = s
        .upload(&s.admin, s.other, "text/plain", b"hello".to_vec())
        .await;
    assert_eq!(file.status, 201);
    let file = file.json();
    assert_eq!(
        file,
        json!({ "id": file["id"], "name": "a note.txt", "contentType": "text/plain", "bytes": 5 })
    );

    let body = json!({ "text": "Look", "fileIds": [file["id"]] });
    assert_eq!(s.post(&s.admin, &path, body.clone()).await.status, 201);
    said(
        &s.post(&s.admin, &path, body).await,
        409,
        "An attached file is unknown or already sent.",
    );
    for unfit in [json!({}), json!({ "text": "a", "fileIds": [0] })] {
        said(
            &s.post(&s.admin, &path, unfit).await,
            400,
            "Send the text and the attached file ids.",
        );
    }
    said(
        &s.post(&s.admin, &path, json!({ "text": " " })).await,
        400,
        "The message is empty.",
    );
    let long = json!({ "text": "x".repeat(10_001) });
    said(
        &s.post(&s.admin, &path, long).await,
        413,
        "The message is too long.",
    );
    let many = json!({ "text": "a", "fileIds": (1..=11).collect::<Vec<i64>>() });
    said(
        &s.post(&s.admin, &path, many).await,
        413,
        "Too many files in one message.",
    );
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM conversation_messages")
        .fetch_one(&s.app.pool)
        .await
        .unwrap();
    assert_eq!(stored, 1);
    assert_eq!(
        s.post(&s.owner, &path, json!({ "text": "a" })).await.status,
        404
    );
}

#[sqlx::test]
async fn a_file_is_checked_by_size_and_bytes_and_a_product_owner_reaches_only_their_request(
    pool: PgPool,
) {
    let s = setup(pool).await;
    let picture = s
        .upload(&s.owner, s.request, "image/jpeg", PNG.to_vec())
        .await;
    assert_eq!(picture.status, 201);
    assert_eq!(picture.json()["contentType"], "image/png");

    said(
        &s.upload(&s.admin, s.other, "application/zip", b"PK".to_vec())
            .await,
        415,
        "Only images (PNG, JPEG, WebP), PDF and text files can be attached.",
    );
    said(
        &s.upload(&s.admin, s.other, "text/plain", Vec::new()).await,
        400,
        "The request has no body: send the file as the body.",
    );
    let large = vec![b'a'; 10 * 1024 * 1024 + 1];
    said(
        &s.upload(&s.admin, s.other, "text/plain", large).await,
        413,
        "The file is larger than 10 MB: shrink it.",
    );
    let full = vec![b'a'; 10 * 1024 * 1024];
    assert_eq!(
        s.upload(&s.admin, s.other, "text/plain", full).await.status,
        201
    );

    let foreign = s
        .upload(&s.owner, s.other, "text/plain", b"a".to_vec())
        .await;
    assert_eq!(foreign.status, 404);
    let signed_out = s.upload("", s.other, "text/plain", b"a".to_vec()).await;
    assert_eq!(signed_out.status, 401);
}

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::Request;
use bauherr_server::attachments::image::{AttachmentKind, AttachmentType};
use bauherr_server::attachments::store::{UploadRequest, request_upload};
use bauherr_server::auth::sha256_hex;
use chrono::TimeDelta;
use common::{NOW, NewRecord, Reply, TestApp, World, at, record};
use serde_json::json;
use sqlx::PgPool;

const PNG: [u8; 12] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 1, 1, 1];
const LEASE: &str = "lease-token";

struct Setup {
    app: TestApp,
    world: World,
    record: i64,
    run: i64,
}

async fn setup(pool: PgPool) -> Setup {
    let app = TestApp::new(pool);
    let world = World::seed(&app.pool, "alpha").await;
    let new = NewRecord {
        number: 1,
        stage: "build",
        waiting_on: "agents",
        data: json!({}),
        events: &[],
    };
    let record = record(&app.pool, &world, at(NOW), new).await;
    let run = sqlx::query_scalar(
        "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, lease_token_hash)
         VALUES ($1, $2, 'build', 'builder', 'claimed', 'f', $3) RETURNING id",
    )
    .bind(world.workspace)
    .bind(record)
    .bind(sha256_hex(LEASE))
    .fetch_one(&app.pool)
    .await
    .unwrap();
    Setup {
        app,
        world,
        record,
        run,
    }
}

impl Setup {
    async fn address(&self) -> String {
        let request = UploadRequest {
            workspace: self.world.workspace,
            record_id: self.record,
            run_id: self.run,
            stage: "build",
            lease_token: LEASE,
            kind: AttachmentKind::Screenshot,
            caption: "List",
            content_type: AttachmentType::Png,
            criterion: Some("c1"),
            proof_sha: Some("abc"),
            screen: None,
            width: None,
            now: self.app.state.clock.now(),
        };
        let mut conn = self.app.pool.acquire().await.unwrap();
        let token = request_upload(&mut conn, &request).await.unwrap().token;
        format!("/api/attachments/upload/{token}")
    }

    /// As an agent sends it: no cookie, no Origin.
    async fn put(&self, path: &str, bytes: Vec<u8>) -> Reply {
        let request = Request::put(path).body(Body::from(bytes)).unwrap();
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
async fn an_address_takes_one_picture_within_the_limits(pool: PgPool) {
    let s = setup(pool).await;
    let path = s.address().await;
    let large = vec![0; 2 * 1024 * 1024 + 1];
    said(
        &s.put(&path, large).await,
        413,
        "The image is larger than 2 MB: shrink it.",
    );
    said(
        &s.put(&path, Vec::new()).await,
        400,
        "The request has no body: send the file with --data-binary.",
    );
    said(
        &s.put(&path, b"plain".to_vec()).await,
        415,
        "The file is not a PNG, JPEG or WebP image, or an HTML page (mockups only).",
    );
    let taken = s.put(&path, PNG.to_vec()).await;
    assert_eq!(taken.status, 201);
    let receipt = taken.json();
    assert!(
        receipt["attachmentId"].is_i64() && receipt["proofId"].is_i64(),
        "{receipt}"
    );
    said(
        &s.put(&path, PNG.to_vec()).await,
        409,
        "This upload address was already used: ask for a new one.",
    );
    let unknown = format!("/api/attachments/upload/{}", "0".repeat(64));
    said(
        &s.put(&unknown, PNG.to_vec()).await,
        404,
        "Unknown upload address.",
    );
}

#[sqlx::test]
async fn an_address_ends_with_its_time_and_its_lease(pool: PgPool) {
    let s = setup(pool).await;
    let (lost, late) = (s.address().await, s.address().await);
    sqlx::query("UPDATE stage_runs SET status = 'queued' WHERE id = $1")
        .bind(s.run)
        .execute(&s.app.pool)
        .await
        .unwrap();
    said(
        &s.put(&lost, PNG.to_vec()).await,
        409,
        "The run no longer holds its lease: stop working on it.",
    );
    s.app.clock.advance(TimeDelta::minutes(10));
    said(
        &s.put(&late, PNG.to_vec()).await,
        410,
        "This upload address expired: ask for a new one.",
    );
}

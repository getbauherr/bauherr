#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;

use std::time::Duration;

use bauherr_core::lifecycle::pairs::{ShotKind, pairs_of};
use bauherr_server::attachments::image::{AttachmentKind, AttachmentType};
use bauherr_server::attachments::pairs::load_shots;
use bauherr_server::attachments::store::{
    UploadRequest, check_upload, receive_upload, request_upload,
};
use bauherr_server::auth::sha256_hex;
use bauherr_server::db::with_record_lock;
use bauherr_server::error::ApiError;
use chrono::TimeDelta;
use common::{NOW, NewRecord, World, at, record};
use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgConnection, PgPool};

const PNG: [u8; 12] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 1, 1, 1];
const JPEG: [u8; 6] = [0xff, 0xd8, 0xff, 0xe0, 2, 2];
const WEBP: &[u8] = b"RIFF\0\0\0\0WEBP\x03\x03";
const HTML: &[u8] = b"<!doctype html><title>mockup</title><p>hi";
const LEASE: &str = "lease-token";

struct Fixture {
    world: World,
    record: i64,
    run: i64,
}

async fn fixture(pool: &PgPool) -> Fixture {
    let world = World::seed(pool, "a").await;
    let record = record(
        pool,
        &world,
        at(NOW),
        NewRecord {
            number: 1,
            stage: "build",
            waiting_on: "agents",
            data: json!({}),
            events: &[],
        },
    )
    .await;
    let run = run(pool, &world, record, "claimed").await;
    Fixture { world, record, run }
}

async fn run(pool: &PgPool, world: &World, record: i64, status: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, lease_token_hash)
         VALUES ($1, $2, 'build', 'builder', $3, 'f', $4) RETURNING id",
    )
    .bind(world.workspace)
    .bind(record)
    .bind(status)
    .bind(sha256_hex(LEASE))
    .fetch_one(pool)
    .await
    .unwrap()
}

fn request(
    fixture: &Fixture,
    kind: AttachmentKind,
    content_type: AttachmentType,
) -> UploadRequest<'static> {
    UploadRequest {
        workspace: fixture.world.workspace,
        record_id: fixture.record,
        run_id: fixture.run,
        stage: "build",
        lease_token: LEASE,
        kind,
        caption: "List",
        content_type,
        criterion: Some("c1"),
        proof_sha: Some("abc"),
        screen: None,
        width: None,
        now: at(NOW),
    }
}

async fn address(pool: &PgPool, request: &UploadRequest<'_>) -> String {
    let mut conn = pool.acquire().await.unwrap();
    request_upload(&mut conn, request).await.unwrap().token
}

fn refusal(error: &ApiError) -> (u16, String) {
    (error.status().as_u16(), error.to_string())
}

#[sqlx::test]
async fn an_address_is_one_time_and_stored_as_a_hash(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let request = request(&fixture, AttachmentKind::Screenshot, AttachmentType::Png);
    let mut conn = pool.acquire().await.unwrap();
    let minted = request_upload(&mut conn, &request).await.unwrap();

    assert_eq!(minted.token.len(), 64);
    assert!(minted.token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(minted.expires_at, at(NOW) + TimeDelta::minutes(10));
    let (token_hash, lease_hash): (String, String) =
        sqlx::query_as("SELECT token_hash, lease_hash FROM attachments")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        (token_hash, lease_hash),
        (sha256_hex(&minted.token), sha256_hex(LEASE))
    );
    check_upload(&mut conn, &minted.token, at(NOW))
        .await
        .unwrap();
}

#[sqlx::test]
async fn an_upload_stores_the_bytes_and_a_screenshot_writes_its_proof(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let cases: [(&[u8], AttachmentType); 3] = [
        (&PNG, AttachmentType::Png),
        (&JPEG, AttachmentType::Jpeg),
        (WEBP, AttachmentType::Webp),
    ];
    for (bytes, kind) in cases {
        let token = address(&pool, &request(&fixture, AttachmentKind::Screenshot, kind)).await;
        let received = receive_upload(&pool, &token, bytes, at(NOW)).await.unwrap();

        let (content_type, size, sha_ok, content, run): (String, i32, bool, Vec<u8>, i64) =
            sqlx::query_as(
                "SELECT content_type, byte_size, sha256 = encode(sha256(content), 'hex'), content, run_id
                 FROM attachments WHERE id = $1",
            )
            .bind(received.attachment_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(content_type, kind.as_str());
        assert_eq!(usize::try_from(size).unwrap(), bytes.len());
        assert!(sha_ok);
        assert_eq!((content.as_slice(), run), (bytes, fixture.run));

        let proof: (i64, String, String, String, String, Option<String>) = sqlx::query_as(
            "SELECT id, criterion, kind, source, sha, body FROM proofs WHERE attachment_id = $1",
        )
        .bind(received.attachment_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(received.proof_id, Some(proof.0));
        assert_eq!(
            (
                proof.1.as_str(),
                proof.2.as_str(),
                proof.3.as_str(),
                proof.4.as_str(),
                proof.5
            ),
            ("c1", "screenshot", "session", "abc", None)
        );
    }
}

#[sqlx::test]
async fn a_mockup_page_is_stored_without_a_proof(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let token = address(
        &pool,
        &request(&fixture, AttachmentKind::Mockup, AttachmentType::Html),
    )
    .await;
    let received = receive_upload(&pool, &token, HTML, at(NOW)).await.unwrap();
    assert_eq!(received.proof_id, None);
    let proofs: i64 = sqlx::query_scalar("SELECT count(*) FROM proofs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(proofs, 0);
}

#[sqlx::test]
async fn bytes_that_do_not_fit_the_announcement_are_refused_and_nothing_is_stored(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let png_token = address(
        &pool,
        &request(&fixture, AttachmentKind::Screenshot, AttachmentType::Png),
    )
    .await;
    let mockup = address(
        &pool,
        &request(&fixture, AttachmentKind::Mockup, AttachmentType::Html),
    )
    .await;
    let big_page = [HTML, &vec![b' '; 1024 * 1024]].concat();
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".as_slice();
    let images = "The file is not a PNG, JPEG or WebP image, or an HTML page (mockups only).";
    let cases: [(&str, &[u8], u16, String); 6] = [
        (&png_token, svg, 415, images.to_owned()),
        (&png_token, &[], 415, images.to_owned()),
        (
            &png_token,
            &JPEG,
            415,
            "The file is image/jpeg, but the upload was announced as image/png.".to_owned(),
        ),
        (
            &png_token,
            HTML,
            415,
            "The file is text/html, but the upload was announced as image/png.".to_owned(),
        ),
        (
            &mockup,
            &big_page,
            413,
            "The HTML page is larger than 1 MB: shrink it.".to_owned(),
        ),
        (
            &mockup,
            &PNG,
            415,
            "The file is image/png, but the upload was announced as text/html.".to_owned(),
        ),
    ];
    for (token, bytes, status, sentence) in cases {
        let error = receive_upload(&pool, token, bytes, at(NOW))
            .await
            .unwrap_err();
        assert_eq!(refusal(&error), (status, sentence));
    }
    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM attachments WHERE content IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, 0);
}

#[sqlx::test]
async fn an_address_is_refused_when_unknown_used_expired_or_without_lease(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let template = request(&fixture, AttachmentKind::Screenshot, AttachmentType::Png);
    let used = address(&pool, &template).await;
    receive_upload(&pool, &used, &PNG, at(NOW)).await.unwrap();
    let old = address(&pool, &template).await;
    let released = address(&pool, &template).await;

    let late = at(NOW) + TimeDelta::minutes(10);
    let unknown = "0".repeat(64);
    let upper = used.to_uppercase();
    let cases = [
        (unknown.as_str(), at(NOW), 404, "Unknown upload address."),
        ("short", at(NOW), 404, "Unknown upload address."),
        (upper.as_str(), at(NOW), 404, "Unknown upload address."),
        (
            used.as_str(),
            at(NOW),
            409,
            "This upload address was already used: ask for a new one.",
        ),
        (
            old.as_str(),
            late,
            410,
            "This upload address expired: ask for a new one.",
        ),
    ];
    for (token, now, status, sentence) in cases {
        let error = receive_upload(&pool, token, &PNG, now).await.unwrap_err();
        assert_eq!(refusal(&error), (status, sentence.to_owned()), "{token}");
    }

    sqlx::query("UPDATE stage_runs SET status = 'released'")
        .execute(&pool)
        .await
        .unwrap();
    let error = receive_upload(&pool, &released, &PNG, at(NOW))
        .await
        .unwrap_err();
    assert_eq!(
        refusal(&error),
        (
            409,
            "The run no longer holds its lease: stop working on it.".to_owned()
        )
    );
    sqlx::query("UPDATE stage_runs SET status = 'claimed', lease_token_hash = $1")
        .bind(sha256_hex("another"))
        .execute(&pool)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let error = check_upload(&mut conn, &released, at(NOW))
        .await
        .unwrap_err();
    assert_eq!(error.status().as_u16(), 409);
}

#[sqlx::test]
async fn a_run_has_twelve_images_and_a_record_thirty(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let template = request(&fixture, AttachmentKind::Screenshot, AttachmentType::Png);
    let mut tokens = Vec::new();
    for _ in 0..12 {
        tokens.push(address(&pool, &template).await);
    }
    let mut conn = pool.acquire().await.unwrap();
    let error = request_upload(&mut conn, &template).await.unwrap_err();
    assert_eq!(
        refusal(&error),
        (
            409,
            "This run already has 12 images: attach no more.".to_owned()
        )
    );

    let late = "f".repeat(64);
    sqlx::query(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
           token_hash, lease_hash, expires_at)
         SELECT workspace_id, record_id, run_id, stage, 'mockup', 'x', 'image/png', $1, lease_hash,
           $2::timestamptz + interval '5 minutes' FROM attachments LIMIT 1",
    )
    .bind(sha256_hex(&late))
    .bind(at(NOW))
    .execute(&pool)
    .await
    .unwrap();
    for token in &tokens {
        receive_upload(&pool, token, &PNG, at(NOW)).await.unwrap();
    }
    let error = receive_upload(&pool, &late, &PNG, at(NOW))
        .await
        .unwrap_err();
    assert_eq!(
        refusal(&error),
        (
            409,
            "This run already has 12 images: attach no more.".to_owned()
        )
    );

    for _ in 0..2 {
        let other = run(&pool, &fixture.world, fixture.record, "submitted").await;
        fill(&pool, &fixture, other, 9).await;
    }
    let next = run(&pool, &fixture.world, fixture.record, "released").await;
    let template = UploadRequest {
        run_id: next,
        ..template
    };
    let error = request_upload(&mut conn, &template).await.unwrap_err();
    assert_eq!(
        refusal(&error),
        (
            409,
            "This record already has 30 images: attach no more.".to_owned()
        )
    );
}

async fn fill(pool: &PgPool, fixture: &Fixture, run: i64, count: i32) {
    sqlx::query(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
           token_hash, lease_hash, expires_at, content, byte_size)
         SELECT $1, $2, $3, 'build', 'mockup', 'x', 'image/png', md5(random()::text || n::text), 'l', now(),
           '\\x01', 1 FROM generate_series(1, $4) n",
    )
    .bind(fixture.world.workspace)
    .bind(fixture.record)
    .bind(run)
    .bind(count)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn pending_addresses_count_until_they_expire_and_expired_ones_are_removed(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let template = request(&fixture, AttachmentKind::Screenshot, AttachmentType::Png);
    for _ in 0..12 {
        address(&pool, &template).await;
    }
    let mut conn = pool.acquire().await.unwrap();
    request_upload(&mut conn, &template).await.unwrap_err();

    let later = UploadRequest {
        now: at(NOW) + TimeDelta::minutes(11),
        ..template
    };
    request_upload(&mut conn, &later).await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
}

#[sqlx::test]
async fn shots_are_the_stored_before_and_after_pictures_in_order(pool: PgPool) {
    let fixture = fixture(&pool).await;
    let add = |kind: &'static str,
               screen: &'static str,
               width: i32,
               sha: &'static str,
               content: bool| {
        let pool = pool.clone();
        let (workspace, record, run) = (fixture.world.workspace, fixture.record, fixture.run);
        async move {
            sqlx::query(
                "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
                   token_hash, lease_hash, expires_at, screen, width, proof_sha, content)
                 VALUES ($1, $2, $3, 'build', $4, 'c', 'image/png', md5(random()::text), 'l', now(), $5, $6, $7,
                   CASE WHEN $8 THEN '\\x01'::bytea END)",
            )
            .bind(workspace)
            .bind(record)
            .bind(run)
            .bind(kind)
            .bind(screen)
            .bind(width)
            .bind(sha)
            .bind(content)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    add("before", "List", 1280, "base", true).await;
    add("after", "List", 1280, "old", true).await;
    add("after", "List", 1280, "head", true).await;
    add("after", "List", 375, "head", true).await;
    add("after", "List", 1280, "pending", false).await;
    add("mockup", "List", 1280, "x", true).await;

    let shots = load_shots(&pool, fixture.record).await.unwrap();
    let seen: Vec<_> = shots
        .iter()
        .map(|s| (s.kind, s.screen.as_str(), s.width, s.sha.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            (ShotKind::Before, "List", 1280, "base"),
            (ShotKind::After, "List", 1280, "old"),
            (ShotKind::After, "List", 1280, "head"),
            (ShotKind::After, "List", 375, "head"),
        ]
    );
    let pairs = pairs_of(&["List".to_owned()], &shots);
    assert_eq!(
        pairs.iter().map(|p| p.width).collect::<Vec<_>>(),
        [1280, 375]
    );
    assert_eq!(
        pairs[0].after.as_ref().map(|s| s.sha.as_str()),
        Some("head")
    );
}

#[sqlx::test]
async fn an_upload_does_not_wait_for_a_ticket_that_advances_on_a_pool_of_two(
    options: PgPoolOptions,
    database: PgConnectOptions,
) {
    let options = options
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(2));
    let pool = options.connect_with(database).await.unwrap();
    let fixture = fixture(&pool).await;
    let first = request(&fixture, AttachmentKind::Screenshot, AttachmentType::Png);
    let tokens = [address(&pool, &first).await, address(&pool, &first).await];

    let received = with_record_lock(&pool, fixture.record, async |_: &mut PgConnection| {
        let upload = receive_upload(&pool, &tokens[0], &PNG, at(NOW));
        let received = tokio::time::timeout(Duration::from_secs(5), upload).await;
        Ok::<_, sqlx::Error>(received.expect("the upload waited for the record lock"))
    })
    .await
    .unwrap();
    assert!(received.unwrap().proof_id.is_some());

    let mut holder = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM records WHERE id = $1 FOR NO KEY UPDATE")
        .bind(fixture.record)
        .execute(&mut *holder)
        .await
        .unwrap();
    let pool_two = pool.clone();
    let token = tokens[1].clone();
    let second =
        tokio::spawn(async move { receive_upload(&pool_two, &token, &PNG, at(NOW)).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !second.is_finished(),
        "two uploads of one record ran at once"
    );
    holder.commit().await.unwrap();
    second.await.unwrap().unwrap();
}

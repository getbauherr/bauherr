//! The one-time upload address of a run and the bytes stored behind it.

use bauherr_core::limits::{HTML_MAX_BYTES, RECORD_IMAGE_MAX, RUN_IMAGE_MAX, UPLOAD_TTL_MS};
use chrono::{DateTime, TimeDelta, Utc};
use constant_time_eq::constant_time_eq;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use super::image::{AttachmentKind, AttachmentType, attachment_type_of, refused};
use crate::auth::{hex, sha256_hex};
use crate::db::transaction;
use crate::error::ApiError;

#[derive(Debug, Clone)]
pub struct UploadRequest<'a> {
    pub workspace: i64,
    pub record_id: i64,
    pub run_id: i64,
    pub stage: &'a str,
    pub lease_token: &'a str,
    pub kind: AttachmentKind,
    pub caption: &'a str,
    pub content_type: AttachmentType,
    pub criterion: Option<&'a str>,
    pub proof_sha: Option<&'a str>,
    pub screen: Option<&'a str>,
    pub width: Option<i32>,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadAddress {
    pub token: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Received {
    pub attachment_id: i64,
    pub proof_id: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct Counts {
    run_images: i64,
    record_images: i64,
}

async fn images_of(
    db: &mut PgConnection,
    run_id: i64,
    record_id: i64,
    pending_after: Option<DateTime<Utc>>,
) -> Result<Counts, sqlx::Error> {
    sqlx::query_as(
        "SELECT count(*) FILTER (WHERE run_id = $1) AS run_images, count(*) AS record_images
         FROM attachments
         WHERE record_id = $2 AND (content IS NOT NULL OR ($3::timestamptz IS NOT NULL AND expires_at > $3))",
    )
    .bind(run_id)
    .bind(record_id)
    .bind(pending_after)
    .fetch_one(db)
    .await
}

#[allow(clippy::cast_possible_wrap)]
fn refuse_over_limit(counts: &Counts) -> Result<(), ApiError> {
    if counts.run_images >= RUN_IMAGE_MAX as i64 {
        return Err(refused(
            409,
            &format!("This run already has {RUN_IMAGE_MAX} images: attach no more."),
        ));
    }
    if counts.record_images >= RECORD_IMAGE_MAX as i64 {
        return Err(refused(
            409,
            &format!("This record already has {RECORD_IMAGE_MAX} images: attach no more."),
        ));
    }
    Ok(())
}

/// Mints an upload address for a picture of a run. Counts unexpired pending addresses against the limits and
/// removes the run's expired ones. The token is shown once; only its hash is stored.
pub async fn request_upload(
    db: &mut PgConnection,
    input: &UploadRequest<'_>,
) -> Result<UploadAddress, ApiError> {
    let counts = images_of(db, input.run_id, input.record_id, Some(input.now)).await?;
    refuse_over_limit(&counts)?;
    sqlx::query(
        "DELETE FROM attachments WHERE run_id = $1 AND content IS NULL AND expires_at <= $2",
    )
    .bind(input.run_id)
    .bind(input.now)
    .execute(&mut *db)
    .await?;
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|error| ApiError::Internal(Box::new(error)))?;
    let token = hex(&random);
    let expires_at = input.now + TimeDelta::milliseconds(UPLOAD_TTL_MS);
    sqlx::query(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
           token_hash, lease_hash, expires_at, criterion, proof_sha, screen, width)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(input.workspace)
    .bind(input.record_id)
    .bind(input.run_id)
    .bind(input.stage)
    .bind(input.kind.as_str())
    .bind(input.caption)
    .bind(input.content_type.as_str())
    .bind(sha256_hex(&token))
    .bind(sha256_hex(input.lease_token))
    .bind(expires_at)
    .bind(input.criterion)
    .bind(input.proof_sha)
    .bind(input.screen)
    .bind(input.width)
    .execute(&mut *db)
    .await?;
    Ok(UploadAddress { token, expires_at })
}

#[derive(sqlx::FromRow)]
struct Pending {
    id: i64,
    workspace_id: i64,
    record_id: i64,
    run_id: i64,
    kind: String,
    content_type: String,
    criterion: Option<String>,
    proof_sha: Option<String>,
    lease_hash: String,
    expires_at: DateTime<Utc>,
    used: bool,
    run_status: String,
    run_lease_hash: Option<String>,
}

macro_rules! pending_select {
    () => {
        "SELECT a.id, a.workspace_id, a.record_id, a.run_id, a.kind, a.content_type, a.criterion, a.proof_sha,
           a.lease_hash, a.expires_at, a.content IS NOT NULL AS used,
           s.status AS run_status, s.lease_token_hash AS run_lease_hash
         FROM attachments a JOIN stage_runs s ON s.id = a.run_id
         WHERE a.token_hash = $1"
    };
}
const PENDING: &str = pending_select!();
const PENDING_LOCKED: &str = concat!(pending_select!(), " FOR UPDATE OF a");

fn is_token(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

async fn pending_of(
    db: &mut PgConnection,
    token: &str,
    now: DateTime<Utc>,
    lock: bool,
) -> Result<Pending, ApiError> {
    let unknown = || refused(404, "Unknown upload address.");
    if !is_token(token) {
        return Err(unknown());
    }
    let sql = if lock { PENDING_LOCKED } else { PENDING };
    let row: Pending = sqlx::query_as(sql)
        .bind(sha256_hex(token))
        .fetch_optional(db)
        .await?
        .ok_or_else(unknown)?;
    if row.used {
        return Err(refused(
            409,
            "This upload address was already used: ask for a new one.",
        ));
    }
    if row.expires_at <= now {
        return Err(refused(
            410,
            "This upload address expired: ask for a new one.",
        ));
    }
    let held = row.run_lease_hash.as_deref().unwrap_or("");
    if row.run_status != "claimed" || !constant_time_eq(held.as_bytes(), row.lease_hash.as_bytes())
    {
        return Err(refused(
            409,
            "The run no longer holds its lease: stop working on it.",
        ));
    }
    Ok(row)
}

/// The checks of `receive_upload` that need no lock, to refuse before the bytes are read.
pub async fn check_upload(
    db: &mut PgConnection,
    token: &str,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    pending_of(db, token, now, false).await.map(|_| ())
}

async fn store(
    tx: &mut PgConnection,
    pending: &Pending,
    bytes: &[u8],
    kind: AttachmentType,
) -> Result<Option<i64>, sqlx::Error> {
    let sha = hex(&Sha256::digest(bytes));
    let size = i32::try_from(bytes.len()).map_err(|error| sqlx::Error::Encode(Box::new(error)))?;
    sqlx::query(
        "UPDATE attachments SET content_type = $2, byte_size = $3, sha256 = $4, content = $5, updated_at = now()
         WHERE id = $1",
    )
    .bind(pending.id)
    .bind(kind.as_str())
    .bind(size)
    .bind(sha)
    .bind(bytes)
    .execute(&mut *tx)
    .await?;
    if pending.kind != AttachmentKind::Screenshot.as_str() {
        return Ok(None);
    }
    let (proof,): (i64,) = sqlx::query_as(
        "INSERT INTO proofs (workspace_id, record_id, criterion, kind, source, sha, attachment_id)
         VALUES ($1, $2, $3, 'screenshot', 'session', $4, $5) RETURNING id",
    )
    .bind(pending.workspace_id)
    .bind(pending.record_id)
    .bind(pending.criterion.as_deref())
    .bind(pending.proof_sha.as_deref())
    .bind(pending.id)
    .fetch_one(tx)
    .await?;
    Ok(Some(proof))
}

/// One upload of a record at a time, by a lock on the record row: a Ticket that advances holds the record
/// lock across forge calls, and an upload that waited for it would keep a pool connection from the advance.
async fn lock_record_row(tx: &mut PgConnection, record_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM records WHERE id = $1 FOR NO KEY UPDATE")
        .bind(record_id)
        .fetch_optional(tx)
        .await?;
    Ok(())
}

/// Stores the bytes behind an upload address. The bytes must sniff as the announced type, the address must be
/// unused, unexpired and bound to a run that still holds its lease; a screenshot also writes its proof.
pub async fn receive_upload(
    pool: &PgPool,
    token: &str,
    bytes: &[u8],
    now: DateTime<Utc>,
) -> Result<Received, ApiError> {
    let Some(kind) = attachment_type_of(bytes) else {
        return Err(refused(
            415,
            "The file is not a PNG, JPEG or WebP image, or an HTML page (mockups only).",
        ));
    };
    if kind == AttachmentType::Html && bytes.len() > HTML_MAX_BYTES {
        return Err(refused(
            413,
            "The HTML page is larger than 1 MB: shrink it.",
        ));
    }
    let first = pending_of(&mut *pool.acquire().await?, token, now, false).await?;
    transaction(pool, async |tx: &mut PgConnection| {
        lock_record_row(tx, first.record_id).await?;
        let pending = pending_of(tx, token, now, true).await?;
        if pending.content_type != kind.as_str() {
            return Err(refused(
                415,
                &format!(
                    "The file is {}, but the upload was announced as {}.",
                    kind.as_str(),
                    pending.content_type
                ),
            ));
        }
        let counts = images_of(tx, pending.run_id, pending.record_id, None).await?;
        refuse_over_limit(&counts)?;
        let proof_id = store(tx, &pending, bytes, kind).await?;
        Ok(Received {
            attachment_id: pending.id,
            proof_id,
        })
    })
    .await
}

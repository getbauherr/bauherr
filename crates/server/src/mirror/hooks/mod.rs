//! The webhook intake: a verified delivery queues one refresh job per item it names, and the job reads the
//! item again.

pub mod reduce;
pub mod store;
pub mod verify;

use axum::http::{HeaderMap, StatusCode};
use bauherr_core::intake::ItemKind;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use self::reduce::{HookItem, Reduced, reduce_github, reduce_gitlab};
use self::store::{Webhook, mark_delivered, open_pulls_at, tracked_source, webhook_of};
use self::verify::{verify_github, verify_gitlab};
use super::sources::live_source;
use super::sync::{Sync, refresh_item};
use super::{BoxError, MirrorError};
use crate::config::Keys;
use crate::jobs::{NewJob, enqueue};

/// The largest delivery the route reads; a longer one is answered 413.
pub const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;
/// The kind of the job that reads one item again.
pub const MIRROR_ITEM: &str = "mirror-item";

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn is_verified(webhook: &Webhook, secret: &str, headers: &HeaderMap, raw: &[u8]) -> bool {
    match webhook.kind.as_str() {
        "github" => verify_github(secret, raw, header(headers, "x-hub-signature-256")),
        "gitlab" => verify_gitlab(secret, header(headers, "x-gitlab-token")),
        _ => false,
    }
}

fn reduced(kind: &str, headers: &HeaderMap, raw: &[u8]) -> Reduced {
    let body = serde_json::from_str(&String::from_utf8_lossy(raw)).unwrap_or(Value::Null);
    if kind == "github" {
        reduce_github(header(headers, "x-github-event").unwrap_or_default(), &body)
    } else {
        reduce_gitlab(header(headers, "x-gitlab-event").unwrap_or_default(), &body)
    }
}

async fn targets_of(
    conn: &mut PgConnection,
    connection: i64,
    reduced: Reduced,
) -> sqlx::Result<Vec<(i64, HookItem)>> {
    let mut targets = Vec::new();
    for item in reduced.items {
        if let Some(source) = tracked_source(&mut *conn, connection, &item.repo).await? {
            targets.push((source, item));
        }
    }
    for head in &reduced.heads {
        let Some(source) = tracked_source(&mut *conn, connection, &head.repo).await? else {
            continue;
        };
        let pulls = open_pulls_at(conn, source, head).await?;
        targets.extend(pulls.into_iter().map(|item| (source, item)));
    }
    Ok(targets)
}

async fn queue_item(
    conn: &mut PgConnection,
    source: i64,
    item: &HookItem,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    let key = format!("{MIRROR_ITEM}:{source}:{}:{}", item.kind, item.number);
    let job = NewJob {
        kind: MIRROR_ITEM,
        payload: json!({ "source": source, "kind": item.kind, "number": item.number }),
        supersede_key: Some(&key),
        run_at: now,
    };
    enqueue(conn, &job).await.map(drop)
}

/// Takes one webhook delivery for the Connection. 401 when the Connection is unknown, has no webhook secret
/// or the delivery does not carry it; else 202, the delivery is noted on the Connection and every item it
/// names in a tracked repository has one queued `mirror-item` job.
pub async fn receive(
    pool: &PgPool,
    keys: &Keys,
    connection: i64,
    headers: &HeaderMap,
    raw: &[u8],
    now: DateTime<Utc>,
) -> Result<StatusCode, MirrorError> {
    let mut conn = pool.acquire().await?;
    let Some(webhook) = webhook_of(&mut *conn, keys, connection).await? else {
        return Ok(StatusCode::UNAUTHORIZED);
    };
    let verified = webhook
        .secret
        .as_ref()
        .is_some_and(|secret| is_verified(&webhook, secret.expose(), headers, raw));
    if !verified {
        return Ok(StatusCode::UNAUTHORIZED);
    }
    mark_delivered(&mut *conn, connection, now).await?;
    let reduced = reduced(&webhook.kind, headers, raw);
    for (source, item) in targets_of(&mut conn, connection, reduced).await? {
        queue_item(&mut conn, source, &item, now).await?;
    }
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
struct ItemJob {
    source: i64,
    kind: ItemKind,
    number: i64,
}

/// The job `mirror-item`: reads the item of the payload again, hands what it stored to
/// [`Neighbours::after_stored`](super::Neighbours::after_stored) and returns how many items that were. A
/// source that is gone or archived stores nothing.
pub async fn run_item_job(sync: &Sync<'_>, payload: &Value) -> Result<usize, MirrorError> {
    let wanted = ItemJob::deserialize(payload)
        .map_err(|error| MirrorError::Outside(BoxError::from(error)))?;
    let Some(source) = live_source(sync.pool, wanted.source).await? else {
        return Ok(0);
    };
    let stored = refresh_item(sync, &source, wanted.kind, wanted.number).await?;
    sync.neighbours
        .after_stored(&source, &stored)
        .await
        .map_err(MirrorError::Outside)?;
    Ok(stored.len())
}

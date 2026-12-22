//! What the webhook intake reads and writes: the secret of a Connection, the source a repository belongs to.

use bauherr_core::intake::ItemKind;
use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection, PgExecutor};

use super::reduce::{HookHead, HookItem};
use crate::config::{Keys, Secret};
use crate::mirror::MirrorError;
use crate::mirror::store::pulls_awaiting_deploy;
use crate::secrets::decrypt;

#[derive(Debug)]
pub struct Webhook {
    /// `github` or `gitlab`; an LLM connection has no webhook.
    pub kind: String,
    /// Never empty.
    pub secret: Option<Secret>,
}

#[derive(FromRow)]
struct WebhookRow {
    kind: String,
    webhook_secret: Option<String>,
}

pub async fn webhook_of(
    db: impl PgExecutor<'_>,
    keys: &Keys,
    connection: i64,
) -> Result<Option<Webhook>, MirrorError> {
    let row: Option<WebhookRow> =
        sqlx::query_as("SELECT kind, webhook_secret FROM connections WHERE id = $1")
            .bind(connection)
            .fetch_optional(db)
            .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let secret = match row.webhook_secret.as_deref() {
        Some(stored) if !stored.is_empty() => Some(decrypt(keys, stored)?),
        _ => None,
    };
    let secret = secret.filter(|plain| !plain.is_empty()).map(Secret::new);
    Ok(Some(Webhook {
        kind: row.kind,
        secret,
    }))
}

pub async fn mark_delivered(
    db: impl PgExecutor<'_>,
    connection: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE connections SET webhook_delivered_at = $2 WHERE id = $1")
        .bind(connection)
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

/// The ticket source of the Connection for `repo`, whatever its case, in a Workspace that is not archived.
pub async fn tracked_source(
    db: impl PgExecutor<'_>,
    connection: i64,
    repo: &str,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT s.id FROM ticket_sources s
         JOIN workspaces w ON w.id = s.workspace_id AND w.archived_at IS NULL
         WHERE s.connection_id = $1 AND lower(s.repo) = lower($2)
         ORDER BY s.id LIMIT 1",
    )
    .bind(connection)
    .bind(repo)
    .fetch_optional(db)
    .await
}

/// The pull requests of the source the commit belongs to: open ones with that head, and merged ones whose
/// Ticket waits for the deployment of that merge commit.
pub async fn open_pulls_at(
    conn: &mut PgConnection,
    source: i64,
    head: &HookHead,
) -> sqlx::Result<Vec<HookItem>> {
    let mut numbers: Vec<i64> = sqlx::query_scalar(
        "SELECT number::bigint FROM mirror_items
         WHERE source_id = $1 AND kind = 'pr' AND state = 'open' AND gone_at IS NULL AND head_sha = $2",
    )
    .bind(source)
    .bind(&head.sha)
    .fetch_all(&mut *conn)
    .await?;
    for pull in pulls_awaiting_deploy(conn, source, None).await? {
        if pull.sha == head.sha && !numbers.contains(&pull.number) {
            numbers.push(pull.number);
        }
    }
    Ok(numbers
        .into_iter()
        .map(|number| HookItem {
            repo: head.repo.clone(),
            kind: ItemKind::Pr,
            number,
        })
        .collect())
}

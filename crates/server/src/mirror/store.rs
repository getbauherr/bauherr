//! The rows of the Mirror: items, comments, checks.

use std::collections::{HashMap, HashSet};

use bauherr_core::intake::ItemKind;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor};

use super::map::{CheckRow, CommentRow, ItemRow};
use crate::store::word_of;

/// Where the items of one ticket source are stored. `touched` collects the items a sync wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemContext {
    pub workspace: i64,
    pub product: i64,
    pub source: i64,
    pub repo: String,
    pub now: DateTime<Utc>,
    pub touched: Vec<i64>,
}

impl ItemContext {
    pub(super) fn touch(&mut self, item: i64) {
        if !self.touched.contains(&item) {
            self.touched.push(item);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownItem {
    pub id: i64,
    pub updated_at: Option<DateTime<Utc>>,
    pub gone: bool,
}

#[derive(FromRow)]
struct KnownRow {
    id: i64,
    number: i64,
    forge_updated_at: Option<DateTime<Utc>>,
    gone: bool,
}

/// What the Mirror holds of the given numbers of a source, by number.
pub async fn known_items(
    db: impl PgExecutor<'_>,
    source: i64,
    numbers: &[i64],
) -> Result<HashMap<i64, KnownItem>, sqlx::Error> {
    if numbers.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<KnownRow> = sqlx::query_as(
        "SELECT id, number::bigint AS number, forge_updated_at, gone_at IS NOT NULL AS gone FROM mirror_items
         WHERE source_id = $1 AND number = ANY($2)",
    )
    .bind(source)
    .bind(numbers)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let known = KnownItem {
                id: row.id,
                updated_at: row.forge_updated_at,
                gone: row.gone,
            };
            (row.number, known)
        })
        .collect())
}

/// Writes the item and returns its id. `updated_at` moves only when the data changed or the item was gone:
/// it is the change stamp the UI polls.
pub async fn upsert_item(
    db: impl PgExecutor<'_>,
    context: &mut ItemContext,
    row: &ItemRow,
) -> Result<i64, sqlx::Error> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO mirror_items AS m (workspace_id, source_id, product_id, repo, number, kind, title, body, state,
           author, author_trusted, author_is_bot, labels, assignees, url, forge_created_at, forge_updated_at,
           forge_closed_at, head_sha, head_ref, base_ref, merge_sha, closes, draft, synced_at, gone_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21,
           $22, $23, $24, $25, NULL)
         ON CONFLICT (workspace_id, repo, number) DO UPDATE SET
           (title, body, state, author, author_trusted, author_is_bot, labels, assignees, url, forge_created_at,
            forge_updated_at, forge_closed_at, head_sha, head_ref, base_ref, merge_sha, closes, draft, kind)
           = (excluded.title, excluded.body, excluded.state, excluded.author, excluded.author_trusted,
              excluded.author_is_bot, excluded.labels, excluded.assignees, excluded.url, excluded.forge_created_at,
              excluded.forge_updated_at, excluded.forge_closed_at, excluded.head_sha, excluded.head_ref,
              excluded.base_ref, excluded.merge_sha, excluded.closes, excluded.draft, excluded.kind),
           source_id = excluded.source_id,
           product_id = excluded.product_id,
           synced_at = excluded.synced_at,
           gone_at = NULL,
           updated_at = CASE WHEN (m.title, m.body, m.state, m.author, m.author_trusted, m.author_is_bot, m.labels,
               m.assignees, m.url, m.forge_created_at, m.forge_updated_at, m.forge_closed_at, m.head_sha,
               m.head_ref, m.base_ref, m.merge_sha, m.closes, m.draft, m.kind)
             IS DISTINCT FROM (excluded.title, excluded.body, excluded.state, excluded.author,
               excluded.author_trusted, excluded.author_is_bot, excluded.labels, excluded.assignees, excluded.url,
               excluded.forge_created_at, excluded.forge_updated_at, excluded.forge_closed_at, excluded.head_sha,
               excluded.head_ref, excluded.base_ref, excluded.merge_sha, excluded.closes, excluded.draft,
               excluded.kind)
             OR m.gone_at IS NOT NULL THEN now() ELSE m.updated_at END
         RETURNING id",
    )
    .bind(context.workspace)
    .bind(context.source)
    .bind(context.product)
    .bind(&context.repo)
    .bind(row.number)
    .bind(row.kind.as_str())
    .bind(&row.title)
    .bind(&row.body)
    .bind(row.state.as_str())
    .bind(&row.author)
    .bind(row.author_trusted)
    .bind(row.author_is_bot)
    .bind(Json(&row.labels))
    .bind(Json(&row.assignees))
    .bind(&row.url)
    .bind(row.forge_created_at)
    .bind(row.forge_updated_at)
    .bind(row.forge_closed_at)
    .bind(&row.head_sha)
    .bind(&row.head_ref)
    .bind(&row.base_ref)
    .bind(&row.merge_sha)
    .bind(Json(&row.closes))
    .bind(row.draft)
    .bind(context.now)
    .fetch_one(db)
    .await?;
    context.touch(id);
    Ok(id)
}

/// When the newest stored comment of the item last changed on the forge.
pub async fn latest_comment_at(
    db: impl PgExecutor<'_>,
    item: i64,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar("SELECT max(forge_updated_at) FROM mirror_comments WHERE item_id = $1")
        .bind(item)
        .fetch_one(db)
        .await
}

pub async fn upsert_comments(
    conn: &mut PgConnection,
    workspace: i64,
    item: i64,
    rows: &[CommentRow],
) -> Result<(), sqlx::Error> {
    for row in rows {
        sqlx::query(
            "INSERT INTO mirror_comments AS m
               (workspace_id, item_id, forge_id, author, body, forge_created_at, forge_updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (item_id, forge_id) DO UPDATE SET
               author = excluded.author, body = excluded.body,
               forge_created_at = excluded.forge_created_at, forge_updated_at = excluded.forge_updated_at,
               updated_at = CASE WHEN (m.author, m.body, m.forge_updated_at)
                 IS DISTINCT FROM (excluded.author, excluded.body, excluded.forge_updated_at)
                 THEN now() ELSE m.updated_at END",
        )
        .bind(workspace)
        .bind(item)
        .bind(&row.forge_id)
        .bind(&row.author)
        .bind(&row.body)
        .bind(row.forge_created_at)
        .bind(row.forge_updated_at)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Writes the checks of one commit of the item. `updated_at` moves only when a check changed.
pub async fn upsert_checks(
    conn: &mut PgConnection,
    workspace: i64,
    item: i64,
    rows: &[CheckRow],
) -> Result<(), sqlx::Error> {
    for row in rows {
        sqlx::query(
            "INSERT INTO mirror_checks AS m (workspace_id, item_id, sha, name, status, conclusion, url, forge_updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (item_id, sha, name) DO UPDATE SET
               status = excluded.status, conclusion = excluded.conclusion, url = excluded.url,
               forge_updated_at = excluded.forge_updated_at,
               updated_at = CASE WHEN (m.status, m.conclusion, m.url, m.forge_updated_at)
                 IS DISTINCT FROM (excluded.status, excluded.conclusion, excluded.url, excluded.forge_updated_at)
                 THEN now() ELSE m.updated_at END",
        )
        .bind(workspace)
        .bind(item)
        .bind(&row.sha)
        .bind(&row.name)
        .bind(&row.status)
        .bind(&row.conclusion)
        .bind(&row.url)
        .bind(row.forge_updated_at)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Numbers of the open pull requests of a live Ticket whose head commit has no check row, an unfinished
/// check, or lacks a check the Product requires.
pub async fn pulls_awaiting_checks(
    db: impl PgExecutor<'_>,
    source: i64,
) -> Result<HashSet<i64>, sqlx::Error> {
    let numbers: Vec<i64> = sqlx::query_scalar(
        "SELECT i.number::bigint FROM mirror_items i
         JOIN records r ON r.workspace_id = i.workspace_id AND r.source_repo = i.repo AND r.pr = i.number
           AND r.waiting_on <> 'nobody'
         JOIN products p ON p.id = r.product_id
         WHERE i.source_id = $1 AND i.kind = 'pr' AND i.state = 'open' AND i.gone_at IS NULL
           AND coalesce(i.head_sha, '') <> '' AND (
             NOT EXISTS (SELECT 1 FROM mirror_checks c WHERE c.item_id = i.id AND c.sha = i.head_sha)
             OR EXISTS (SELECT 1 FROM mirror_checks c
               WHERE c.item_id = i.id AND c.sha = i.head_sha AND c.status <> 'completed')
             OR EXISTS (SELECT 1 FROM unnest(string_to_array(coalesce(p.required_checks, ''), ',')) AS n
               WHERE btrim(n) <> '' AND NOT EXISTS (SELECT 1 FROM mirror_checks c
                 WHERE c.item_id = i.id AND c.sha = i.head_sha AND c.name = btrim(n))))",
    )
    .bind(source)
    .fetch_all(db)
    .await?;
    Ok(numbers.into_iter().collect())
}

/// A merged pull request whose Ticket waits for the deployment of merge commit `sha`.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct AwaitingDeploy {
    pub item_id: i64,
    pub number: i64,
    pub sha: String,
    pub staging_url: Option<String>,
}

/// The pull requests of Tickets at Ship that wait on agents, of Products with deploy checks or a staging
/// address; only pull request `number` when given.
pub async fn pulls_awaiting_deploy(
    db: impl PgExecutor<'_>,
    source: i64,
    number: Option<i64>,
) -> Result<Vec<AwaitingDeploy>, sqlx::Error> {
    sqlx::query_as(
        "SELECT i.id AS item_id, i.number::bigint AS number, m.sha, p.staging_url FROM records r
         JOIN products p ON p.id = r.product_id
           AND (coalesce(p.deploy_checks, '') ~ '[^,[:space:]]' OR coalesce(p.staging_url, '') ~ '[^[:space:]]')
         JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo
           AND i.number = r.pr AND i.kind = 'pr'
         CROSS JOIN LATERAL (
           SELECT e.data->>'sha' AS sha FROM events e
           WHERE e.record_id = r.id AND e.type = 'ship.merged' ORDER BY e.id DESC LIMIT 1) m
         WHERE i.source_id = $1 AND i.gone_at IS NULL AND r.stage = 'ship' AND r.waiting_on = 'agents'
           AND m.sha IS NOT NULL AND ($2::bigint IS NULL OR i.number = $2)",
    )
    .bind(source)
    .bind(number)
    .fetch_all(db)
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenItem {
    pub number: i64,
    pub kind: ItemKind,
}

impl FromRow<'_, sqlx::postgres::PgRow> for OpenItem {
    fn from_row(row: &sqlx::postgres::PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            number: sqlx::Row::try_get(row, "number")?,
            kind: word_of(row, "kind", ItemKind::from_word)?,
        })
    }
}

pub async fn open_items(
    db: impl PgExecutor<'_>,
    source: i64,
) -> Result<Vec<OpenItem>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number::bigint AS number, kind FROM mirror_items
         WHERE source_id = $1 AND state = 'open' AND gone_at IS NULL",
    )
    .bind(source)
    .fetch_all(db)
    .await
}

pub async fn gone_numbers(db: impl PgExecutor<'_>, source: i64) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT number::bigint FROM mirror_items WHERE source_id = $1 AND gone_at IS NOT NULL",
    )
    .bind(source)
    .fetch_all(db)
    .await
}

/// Marks an item the forge no longer shows; search, reactions and views leave it out.
pub async fn set_gone(
    db: impl PgExecutor<'_>,
    source: i64,
    number: i64,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE mirror_items SET gone_at = $3, updated_at = now()
         WHERE source_id = $1 AND number = $2 AND gone_at IS NULL",
    )
    .bind(source)
    .bind(number)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn clear_gone(
    db: impl PgExecutor<'_>,
    source: i64,
    number: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE mirror_items SET gone_at = NULL, updated_at = now()
         WHERE source_id = $1 AND number = $2 AND gone_at IS NOT NULL",
    )
    .bind(source)
    .bind(number)
    .execute(db)
    .await?;
    Ok(())
}

/// An open pull request of a Ticket at Verify or Ship whose mergeability may need a read.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct AwaitingMerge {
    pub item_id: i64,
    pub number: i64,
    pub head_sha: String,
    pub base_ref: String,
    /// `<head sha>@<base sha>` of the last read that got an answer.
    pub checked: Option<String>,
}

pub async fn pulls_awaiting_mergeability(
    db: impl PgExecutor<'_>,
    source: i64,
) -> Result<Vec<AwaitingMerge>, sqlx::Error> {
    sqlx::query_as(
        "SELECT i.id AS item_id, i.number::bigint AS number, i.head_sha, i.base_ref, i.merge_check AS checked
         FROM mirror_items i
         JOIN records r ON r.workspace_id = i.workspace_id AND r.source_repo = i.repo AND r.pr = i.number
           AND r.waiting_on <> 'nobody' AND r.stage IN ('verify', 'ship')
         WHERE i.source_id = $1 AND i.kind = 'pr' AND i.state = 'open' AND i.gone_at IS NULL
           AND coalesce(i.head_sha, '') <> '' AND coalesce(i.base_ref, '') <> ''",
    )
    .bind(source)
    .fetch_all(db)
    .await
}

/// `conflict_sha` is the head commit that conflicts with its base, `None` when it merges cleanly.
pub async fn save_mergeability(
    db: impl PgExecutor<'_>,
    item: i64,
    merge_check: Option<&str>,
    conflict_sha: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE mirror_items SET merge_check = $2, conflict_sha = $3, updated_at = now() WHERE id = $1",
    )
    .bind(item)
    .bind(merge_check)
    .bind(conflict_sha)
    .execute(db)
    .await?;
    Ok(())
}

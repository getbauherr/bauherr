//! The poll of every live ticket source, and the refresh of one item a webhook named.

use bauherr_core::intake::ItemKind;
use bauherr_forge::{ForgeRead, Issue, IssueRef};
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::{PgConnection, PgPool};

use super::facts::refresh_facts;
use super::map::{
    comment_row, error_text, is_due, item_from_issue, later_of, lookback_from, take_batch,
};
use super::pulls::{
    BATCH, is_current, reconcile, store_pull, sync_deploy_checks, sync_mergeability, sync_pulls,
};
use super::sources::{SourcePatch, SourceRow, finish_source, live_sources, save_cursor};
use super::store::{ItemContext, known_items, latest_comment_at, upsert_comments, upsert_item};
use super::{MirrorError, Neighbours};
use crate::clock::Clock;
use crate::forge_io::limits::{PauseReason, PollSource, hold_for_error, poll_waits, save_budget};
use crate::forge_io::reader::{ForgeReader, reader_for};
use crate::state::Forges;

/// How far behind the cursor the hourly second look starts: the forge can show a change late.
pub const LOOKBACK_HOURS: i64 = 6;
const LOOKBACK_EVERY: TimeDelta = TimeDelta::hours(1);
const RECONCILE_EVERY: TimeDelta = TimeDelta::hours(24);

/// What a sync runs on.
#[derive(Clone, Copy)]
pub struct Sync<'a> {
    pub pool: &'a PgPool,
    pub forges: &'a dyn Forges,
    pub clock: &'a dyn Clock,
    pub neighbours: &'a dyn Neighbours,
}

/// How many sources a run polled, how many failed, and how many it left alone for a forge hold or a low
/// budget.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncResult {
    pub synced: u32,
    pub failed: u32,
    pub paused: u32,
}

fn context_of(source: &SourceRow, now: DateTime<Utc>) -> ItemContext {
    ItemContext {
        workspace: source.workspace,
        product: source.product,
        source: source.id,
        repo: source.repo.clone(),
        now,
        touched: Vec::new(),
    }
}

struct StoredIssue {
    item: i64,
    issue: Issue,
}

async fn store_issue(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
    number: i64,
) -> Result<StoredIssue, MirrorError> {
    let issue = forge.get_issue(&context.repo, number).await?;
    let item = upsert_item(&mut *conn, context, &item_from_issue(&issue)).await?;
    let since = latest_comment_at(&mut *conn, item).await?;
    let comments = forge
        .list_issue_comments(&context.repo, number, since)
        .await?;
    let rows: Vec<_> = comments.iter().map(comment_row).collect();
    upsert_comments(conn, context.workspace, item, &rows).await?;
    Ok(StoredIssue { item, issue })
}

struct Polled {
    cursor: Option<DateTime<Utc>>,
    truncated: bool,
    stored: usize,
}

async fn poll_issues(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
    neighbours: &dyn Neighbours,
    since: Option<DateTime<Utc>>,
) -> Result<Polled, MirrorError> {
    let changes = forge.poll_issues(&context.repo, since).await?;
    let numbers: Vec<i64> = changes.iter().map(|change| change.number).collect();
    let known = known_items(&mut *conn, context.source, &numbers).await?;
    let fresh: Vec<&IssueRef> = changes
        .iter()
        .filter(|change| !is_current(known.get(&change.number), change.updated_at))
        .collect();
    let (batch, truncated) = take_batch(&fresh, BATCH, |change| change.updated_at);
    let mut stored = Vec::with_capacity(batch.len());
    for change in batch {
        stored.push(store_issue(conn, context, forge, change.number).await?);
    }
    for issue in &stored {
        neighbours
            .sync_relations(conn, context, issue.item, &issue.issue)
            .await
            .map_err(MirrorError::Outside)?;
    }
    let reached = if truncated {
        batch.last().copied()
    } else {
        changes.last()
    };
    Ok(Polled {
        cursor: reached.map(|change| change.updated_at),
        truncated,
        stored: batch.len(),
    })
}

struct One<'a> {
    conn: &'a mut PgConnection,
    forge: &'a dyn ForgeRead,
    neighbours: &'a dyn Neighbours,
}

async fn periodic(
    one: &mut One<'_>,
    context: &mut ItemContext,
    source: &SourceRow,
    cursor: Option<DateTime<Utc>>,
    patch: &mut SourcePatch,
) -> Result<(), MirrorError> {
    if source.imported_at.is_none() {
        return Ok(());
    }
    if let Some(cursor) = cursor
        && is_due(source.lookback_at, context.now, LOOKBACK_EVERY)
    {
        let since = Some(lookback_from(cursor, LOOKBACK_HOURS));
        let late = poll_issues(one.conn, context, one.forge, one.neighbours, since).await?;
        if !late.truncated {
            patch.lookback_at = Some(context.now);
        }
    }
    if is_due(source.reconciled_at, context.now, RECONCILE_EVERY) {
        reconcile(one.conn, context, one.forge).await?;
        patch.reconciled_at = Some(context.now);
    }
    Ok(())
}

fn facts_are_due(source: &SourceRow, now: DateTime<Utc>) -> bool {
    source.facts_at.is_none()
        || (source.imported_at.is_some() && is_due(source.reconciled_at, now, RECONCILE_EVERY))
}

async fn sync_one(
    mut one: One<'_>,
    source: &SourceRow,
    now: DateTime<Utc>,
) -> Result<Vec<i64>, MirrorError> {
    let mut context = context_of(source, now);
    let polled = poll_issues(
        one.conn,
        &mut context,
        one.forge,
        one.neighbours,
        source.cursor,
    )
    .await?;
    let cursor = later_of(source.cursor, polled.cursor);
    let moved = cursor.filter(|cursor| Some(*cursor) != source.cursor);
    if let Some(cursor) = moved {
        save_cursor(&mut *one.conn, source.id, cursor).await?;
    }
    let imported = source.imported_at.is_some();
    let pulls = sync_pulls(one.conn, &mut context, one.forge, imported).await?;
    sync_mergeability(one.conn, &mut context, one.forge).await?;
    sync_deploy_checks(one.conn, &mut context, one.forge, None).await?;
    let idle = !polled.truncated && polled.stored == 0 && pulls.fresh == 0;
    let mut patch = SourcePatch {
        cursor: moved,
        ..SourcePatch::default()
    };
    periodic(&mut one, &mut context, source, cursor, &mut patch).await?;
    if facts_are_due(source, now) {
        patch.error = refresh_facts(one.conn, source, one.forge, one.neighbours, now).await;
    }
    if !imported && idle {
        patch.imported_at = Some(now);
    }
    finish_source(&mut *one.conn, source.id, &patch, now).await?;
    Ok(context.touched)
}

impl Sync<'_> {
    async fn poll(
        &self,
        source: &SourceRow,
        forge: &ForgeReader,
        now: DateTime<Utc>,
    ) -> Result<(), MirrorError> {
        let stored = {
            let mut conn = self.pool.acquire().await?;
            let one = One {
                conn: &mut conn,
                forge: forge.as_ref(),
                neighbours: self.neighbours,
            };
            sync_one(one, source, now).await?
        };
        self.neighbours
            .after_stored(source, &stored)
            .await
            .map_err(MirrorError::Outside)
    }

    async fn failed(
        &self,
        source: &SourceRow,
        error: &MirrorError,
        now: DateTime<Utc>,
    ) -> Result<bool, sqlx::Error> {
        let mut conn = self.pool.acquire().await?;
        let held = match error.forge() {
            Some(forge_error) => {
                hold_for_error(&mut conn, source.connection, forge_error, now).await?
            }
            None => None,
        };
        if held.is_some_and(|hold| hold.reason == PauseReason::RateLimit) {
            return Ok(true);
        }
        let patch = SourcePatch {
            error: Some(error_text(error)),
            ..SourcePatch::default()
        };
        finish_source(&mut *conn, source.id, &patch, now).await?;
        Ok(false)
    }
}

/// Polls every ticket source of a Workspace that is not archived, one after the other. The failure of one
/// source is stored on it and does not stop the others; a used-up rate limit pauses the source without an
/// error.
pub async fn sync_sources(sync: &Sync<'_>) -> Result<SyncResult, sqlx::Error> {
    let mut result = SyncResult::default();
    for source in live_sources(sync.pool).await? {
        let now = sync.clock.now();
        let poll = PollSource {
            id: source.id,
            connection: source.connection,
        };
        if poll_waits(&mut *sync.pool.acquire().await?, poll, now).await? {
            result.paused += 1;
            continue;
        }
        let (forge, outcome) = match reader_for(sync.forges, source.connection).await {
            Ok(forge) => {
                let outcome = sync.poll(&source, &forge, now).await;
                (Some(forge), outcome)
            }
            Err(error) => (None, Err(error.into())),
        };
        match outcome {
            Ok(()) => result.synced += 1,
            Err(error) if sync.failed(&source, &error, now).await? => result.paused += 1,
            Err(_) => result.failed += 1,
        }
        if let Some(forge) = forge {
            save_budget(sync.pool, source.connection, forge.budget()).await?;
        }
    }
    Ok(result)
}

/// Reads one issue or pull request again and returns the items it wrote. An issue brings its comments and
/// relations, a pull request its checks and the checks of its deployment.
pub async fn refresh_item(
    sync: &Sync<'_>,
    source: &SourceRow,
    kind: ItemKind,
    number: i64,
) -> Result<Vec<i64>, MirrorError> {
    let forge = reader_for(sync.forges, source.connection).await?;
    let mut context = context_of(source, sync.clock.now());
    let mut conn = sync.pool.acquire().await?;
    if kind == ItemKind::Pr {
        let pull = forge.get_pull_request(&source.repo, number).await?;
        store_pull(&mut conn, &mut context, forge.as_ref(), &pull).await?;
        sync_deploy_checks(&mut conn, &mut context, forge.as_ref(), Some(number)).await?;
    } else {
        let stored = store_issue(&mut conn, &mut context, forge.as_ref(), number).await?;
        sync.neighbours
            .sync_relations(&mut conn, &context, stored.item, &stored.issue)
            .await
            .map_err(MirrorError::Outside)?;
    }
    Ok(context.touched)
}

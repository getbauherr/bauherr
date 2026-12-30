//! What a Ticket's reactions read from the Mirror, and which Tickets a change concerns.

use bauherr_core::events::{AppEvent, EventType, WriteKind};
use bauherr_core::intake::{self, ItemState, question_posted_at};
use bauherr_core::lifecycle::deploy::starts_deploy_wait;
use bauherr_core::lifecycle::{Config, Step, WaitOn, next};
use bauherr_core::state::State;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgConnection, PgExecutor, Row};

use super::react::{DeployCheck, DeployWait, ReactCheck, ReactComment, ReactInput, ReactItem};
use crate::store::events::StoredEvent;
use crate::store::records::StoredRecord;
use crate::store::word_of;

struct Found {
    id: i64,
    item: ReactItem,
}

impl FromRow<'_, PgRow> for Found {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        let head_sha: Option<String> = row.try_get("head_sha")?;
        let conflict_sha: Option<String> = row.try_get("conflict_sha")?;
        Ok(Self {
            id: row.try_get("id")?,
            item: ReactItem {
                state: word_of(row, "state", ItemState::from_word)?,
                conflicts: conflict_sha.is_some() && conflict_sha == head_sha,
                head_sha,
                merge_sha: row.try_get("merge_sha")?,
                base_ref: row.try_get("base_ref")?,
            },
        })
    }
}

async fn find_item(
    db: impl PgExecutor<'_>,
    workspace: i64,
    repo: &str,
    number: i64,
) -> sqlx::Result<Option<Found>> {
    sqlx::query_as(
        "SELECT id, state, head_sha, merge_sha, base_ref, conflict_sha FROM mirror_items
         WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND gone_at IS NULL",
    )
    .bind(workspace)
    .bind(repo)
    .bind(number)
    .fetch_optional(db)
    .await
}

#[derive(FromRow)]
struct CommentRow {
    author: Option<String>,
    body: Option<String>,
    at: DateTime<Utc>,
}

async fn read_comments(db: impl PgExecutor<'_>, item: i64) -> sqlx::Result<Vec<ReactComment>> {
    let rows: Vec<CommentRow> = sqlx::query_as(
        "SELECT author, body, forge_created_at AS at FROM mirror_comments WHERE item_id = $1",
    )
    .bind(item)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| ReactComment {
            author: row.author.unwrap_or_default(),
            body: row.body.unwrap_or_default(),
            created_at: row.at,
        })
        .collect())
}

#[derive(FromRow)]
struct CheckRow {
    name: String,
    status: Option<String>,
    conclusion: Option<String>,
    at: DateTime<Utc>,
}

async fn read_checks(db: impl PgExecutor<'_>, item: i64, sha: &str) -> sqlx::Result<Vec<CheckRow>> {
    sqlx::query_as(
        "SELECT name, status, conclusion, updated_at AS at FROM mirror_checks WHERE item_id = $1 AND sha = $2",
    )
    .bind(item)
    .bind(sha)
    .fetch_all(db)
    .await
}

fn deploy_since(events: &[StoredEvent]) -> Option<DateTime<Utc>> {
    events
        .iter()
        .rfind(|stored| starts_deploy_wait(&stored.event))
        .map(|stored| stored.created_at)
}

async fn load_deploy_wait(
    conn: &mut PgConnection,
    stored: &StoredRecord,
    state: &State,
    events: &[StoredEvent],
    config: &Config,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<DeployWait>> {
    let step = next(&stored.record, state, config, &[]);
    let (Step::Wait { on: WaitOn::Deploy }, Some(since), Some(patch), Some(merge_sha)) =
        (step, deploy_since(events), &state.patch, &state.merge_sha)
    else {
        return Ok(None);
    };
    let repo = &stored.record.source.repo;
    let Some(pull) = find_item(&mut *conn, stored.workspace, repo, patch.pr).await? else {
        return Ok(None);
    };
    let checks = read_checks(conn, pull.id, merge_sha).await?;
    Ok(Some(DeployWait {
        names: config.deploy_names.clone(),
        since,
        limit_minutes: config.deploy_wait_minutes,
        now,
        checks: checks
            .into_iter()
            .map(|check| DeployCheck {
                name: check.name,
                status: check.status.unwrap_or_default(),
                conclusion: check.conclusion,
                updated_at: check.at,
            })
            .collect(),
    }))
}

fn close_written(events: &[StoredEvent]) -> bool {
    let after_close = events
        .iter()
        .rposition(|stored| stored.event.kind() == EventType::TicketClosed)
        .map_or(0, |closed| closed + 1);
    events[after_close..].iter().any(|stored| {
        matches!(
            stored.event,
            AppEvent::ForgeWriteDone {
                kind: WriteKind::Close,
                ..
            }
        )
    })
}

fn posted_at(events: &[StoredEvent]) -> Option<DateTime<Utc>> {
    let events: Vec<intake::StoredEvent> = events
        .iter()
        .map(|stored| intake::StoredEvent {
            id: stored.id,
            created_at: stored.created_at,
            event: stored.event.clone(),
        })
        .collect();
    question_posted_at(&events)
}

/// What the reactions of a Ticket decide on, or nothing when its issue is not in the Mirror.
pub async fn load_react_input(
    conn: &mut PgConnection,
    stored: &StoredRecord,
    state: &State,
    events: &[StoredEvent],
    config: &Config,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<ReactInput>> {
    let source = &stored.record.source;
    let Some(issue) = find_item(&mut *conn, stored.workspace, &source.repo, source.number).await?
    else {
        return Ok(None);
    };
    let pull = match &state.patch {
        Some(patch) => find_item(&mut *conn, stored.workspace, &source.repo, patch.pr).await?,
        None => None,
    };
    let checks = match (&pull, &state.patch) {
        (Some(pull), Some(patch)) => read_checks(&mut *conn, pull.id, &patch.head_sha).await?,
        _ => Vec::new(),
    };
    Ok(Some(ReactInput {
        record: stored.record.clone(),
        state: state.clone(),
        posted_at: posted_at(events),
        issue: issue.item,
        pull: pull.map(|pull| pull.item),
        comments: read_comments(&mut *conn, issue.id).await?,
        checks: checks
            .into_iter()
            .map(|check| ReactCheck {
                name: check.name,
                status: check.status.unwrap_or_default(),
                conclusion: check.conclusion,
            })
            .collect(),
        required_names: config.required_check_names.clone(),
        deploy: load_deploy_wait(conn, stored, state, events, config, now).await?,
        close_written: close_written(events),
    }))
}

/// The Tickets the given mirror items concern: the Ticket of an issue; for a pull request every Ticket of the
/// repository in Verify or Ship, and the Ticket that adopted it.
pub async fn records_of_items(db: impl PgExecutor<'_>, items: &[i64]) -> sqlx::Result<Vec<i64>> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_scalar(
        "SELECT DISTINCT r.id FROM records r
         JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo
         WHERE i.id = ANY($1)
           AND ((i.kind = 'issue' AND i.number = r.source_number)
             OR (i.kind = 'pr' AND (r.stage IN ('verify', 'ship')
               OR (r.data->'source'->'adopted' IS NOT NULL AND r.pr = i.number))))",
    )
    .bind(items)
    .fetch_all(db)
    .await
}

/// Every Ticket that is not done and still waits on someone, is parked, or was closed on the forge or
/// archived: the ones the sweep looks at.
pub async fn open_records(db: impl PgExecutor<'_>) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar(
        "SELECT id FROM records WHERE stage <> 'done' AND (waiting_on <> 'nobody' OR parked IS NOT NULL
           OR (SELECT e.data->>'reason' FROM events e WHERE e.record_id = records.id
             AND e.type IN ('ticket.closed', 'ticket.restored') ORDER BY e.id DESC LIMIT 1)
             IN ('archived', 'closed-on-forge'))
         ORDER BY id",
    )
    .fetch_all(db)
    .await
}

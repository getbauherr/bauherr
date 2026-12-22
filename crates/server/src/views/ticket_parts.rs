//! The pieces of the ticket page that come from the runs, proofs and the mirror: runs, proofs, the issue and
//! pull request items, their checks and the other pull requests that close the issue.

use bauherr_core::events::{AppEvent, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordError;
use bauherr_core::runs::schema::{
    AgentsFile, DocumentScope, RunStatus, StoredContext, StoredMemory,
};
use bauherr_core::runs::steps::{CriteriaChecks, StoredStep};
use bauherr_core::views::iso::iso;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use crate::store::events::StoredEvent;
use crate::store::records::StoredRecord;
use crate::store::{Result, StoreError};

pub(crate) fn corrupt(sentence: String) -> StoreError {
    StoreError::Record(RecordError::CorruptRecord(sentence))
}

fn run_word<T>(id: i64, what: &str, text: &str, read: fn(&str) -> Option<T>) -> Result<T> {
    read(text).ok_or_else(|| {
        corrupt(format!(
            "Run {id} does not parse at {what}: unknown word {text:?}: repair the stored data."
        ))
    })
}

/// A run of a ticket as the page lists it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunView {
    pub id: i64,
    pub stage: Stage,
    pub role: Role,
    pub status: RunStatus,
    pub leased_by: Option<String>,
    #[ts(type = "Array<import(\"../../core/run/steps\").RunStep>")]
    pub steps: Vec<StoredStep>,
    pub error: Option<String>,
    pub cost_usd: Option<f64>,
    pub model: Option<String>,
    #[ts(type = "import(\"../../core/run/steps\").CriteriaChecks")]
    pub criteria_checks: CriteriaChecks,
    #[ts(type = "import(\"../../core/run/schema\").StoredContext | null")]
    pub context: Option<StoredContext>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub beat_at: String,
}

#[derive(FromRow)]
struct RunRow {
    id: i64,
    stage: String,
    role: String,
    status: String,
    leased_by: Option<String>,
    steps: Value,
    error: Option<String>,
    cost_micro_usd: Option<i64>,
    model: Option<String>,
    criteria_checks: Option<Value>,
    context: Option<Value>,
    started_at: Option<DateTime<Utc>>,
    finished_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
}

/// The context of a run as stored: similar ticket ids, the memory parts given, the AGENTS.md state.
pub(crate) fn context_of(id: i64, value: &Value) -> Result<StoredContext> {
    let bad = || {
        corrupt(format!(
            "Run {id} does not parse at context: repair the stored data."
        ))
    };
    let object = value.as_object().ok_or_else(bad)?;
    let similar = object
        .get("similar")
        .and_then(Value::as_array)
        .ok_or_else(bad)?
        .iter()
        .map(|item| item.as_i64().ok_or_else(bad))
        .collect::<Result<Vec<_>>>()?;
    let memory = match object.get("memory") {
        None | Some(Value::Null) => None,
        Some(parts) => Some(
            parts
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .map(|part| {
                    let scope = part.get("scope").and_then(Value::as_str).ok_or_else(bad)?;
                    let text = part.get("text").and_then(Value::as_str).ok_or_else(bad)?;
                    Ok(StoredMemory {
                        scope: DocumentScope::from_word(scope).ok_or_else(bad)?,
                        text: text.to_owned(),
                    })
                })
                .collect::<Result<Vec<_>>>()?,
        ),
    };
    let file = object.get("agentsFile").ok_or_else(bad)?;
    let flag = |key| file.get(key).and_then(Value::as_bool).ok_or_else(bad);
    Ok(StoredContext {
        similar,
        memory,
        agents_file: AgentsFile {
            given: flag("given")?,
            cut: flag("cut")?,
        },
    })
}

#[allow(clippy::cast_precision_loss)]
pub(crate) fn dollars(micro: Option<i64>) -> Option<f64> {
    micro.map(|micro| micro as f64 / 1_000_000.0)
}

fn run_of(row: RunRow) -> Result<RunView> {
    let steps = serde_json::from_value(row.steps).map_err(|error| {
        corrupt(format!(
            "Run {} does not parse at steps: {error}: repair the stored data.",
            row.id
        ))
    })?;
    let criteria_checks = match &row.criteria_checks {
        None | Some(Value::Null) => CriteriaChecks::new(),
        Some(value) => serde_json::from_value::<CriteriaChecks>(value.clone()).map_err(|_| {
            corrupt(format!(
                "Run {} does not parse at criteriaChecks: repair the stored data.",
                row.id
            ))
        })?,
    };
    Ok(RunView {
        id: row.id,
        stage: run_word(row.id, "stage", &row.stage, Stage::from_word)?,
        role: run_word(row.id, "role", &row.role, Role::from_word)?,
        status: run_word(row.id, "status", &row.status, RunStatus::from_word)?,
        leased_by: row.leased_by,
        steps,
        error: row.error,
        cost_usd: dollars(row.cost_micro_usd),
        model: row.model,
        criteria_checks,
        context: row
            .context
            .filter(|value| !value.is_null())
            .map(|value| context_of(row.id, &value))
            .transpose()?,
        started_at: row.started_at.as_ref().map(iso),
        finished_at: row.finished_at.as_ref().map(iso),
        beat_at: iso(&row.updated_at),
    })
}

/// The runs of a record, oldest first.
pub async fn load_runs(db: impl PgExecutor<'_>, record_id: i64) -> Result<Vec<RunView>> {
    let rows: Vec<RunRow> = sqlx::query_as(
        "SELECT id, stage, role, status, leased_by, steps, error, cost_micro_usd, model, criteria_checks, \
           context, started_at, finished_at, updated_at \
         FROM stage_runs WHERE record_id = $1 ORDER BY id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    rows.into_iter().map(run_of).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ProofAttachment {
    pub id: i64,
    pub caption: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ProofView {
    pub id: i64,
    pub kind: String,
    pub source: String,
    pub sha: String,
    pub body: Option<String>,
    pub url: Option<String>,
    pub attachment: Option<ProofAttachment>,
}

/// The proofs of one criterion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ProofGroup {
    pub criterion: String,
    pub proofs: Vec<ProofView>,
}

#[derive(FromRow)]
struct ProofRow {
    id: i64,
    criterion: String,
    kind: String,
    source: String,
    sha: String,
    body: Option<String>,
    url: Option<String>,
    attachment_id: Option<i64>,
    caption: Option<String>,
}

/// The proofs of a record grouped by criterion; a picture counts only once its bytes were uploaded.
pub async fn load_proofs(db: impl PgExecutor<'_>, record_id: i64) -> Result<Vec<ProofGroup>> {
    let rows: Vec<ProofRow> = sqlx::query_as(
        "SELECT p.id, p.criterion, p.kind, p.source, p.sha, p.body, p.url, p.attachment_id, a.caption \
         FROM proofs p LEFT JOIN attachments a ON a.id = p.attachment_id AND a.content IS NOT NULL \
         WHERE p.record_id = $1 ORDER BY p.criterion, p.id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    let mut groups: Vec<ProofGroup> = Vec::new();
    for row in rows {
        let proof = ProofView {
            id: row.id,
            kind: row.kind,
            source: row.source,
            sha: row.sha,
            body: row.body,
            url: row.url,
            attachment: row.attachment_id.map(|id| ProofAttachment {
                id,
                caption: row.caption.unwrap_or_default(),
            }),
        };
        match groups
            .last_mut()
            .filter(|group| group.criterion == row.criterion)
        {
            Some(group) => group.proofs.push(proof),
            None => groups.push(ProofGroup {
                criterion: row.criterion,
                proofs: vec![proof],
            }),
        }
    }
    Ok(groups)
}

/// The pull request of the ticket: the adopted one, else the one of its last build.
pub fn pull_number_of(stored: &StoredRecord, events: &[StoredEvent]) -> Option<i64> {
    stored
        .record
        .source
        .adopted
        .as_ref()
        .map(|a| a.pr)
        .or_else(|| {
            events.iter().rev().find_map(|stored| match &stored.event {
                AppEvent::BuildSubmitted { pr, .. } => Some(*pr),
                _ => None,
            })
        })
}

/// A mirrored issue or pull request; absent text columns read as empty.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct MirrorItem {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub url: String,
    pub state: String,
    pub head_sha: String,
    pub author: String,
}

/// The mirror item of `repo` and `number` in the Workspace.
pub async fn load_item(
    db: impl PgExecutor<'_>,
    workspace: i64,
    repo: &str,
    number: i64,
) -> sqlx::Result<Option<MirrorItem>> {
    sqlx::query_as(
        "SELECT id, title, coalesce(body, '') AS body, coalesce(url, '') AS url, state, \
           coalesce(head_sha, '') AS head_sha, coalesce(author, '') AS author \
         FROM mirror_items WHERE workspace_id = $1 AND repo = $2 AND number = $3",
    )
    .bind(workspace)
    .bind(repo)
    .bind(i32::try_from(number).unwrap_or(i32::MAX))
    .fetch_optional(db)
    .await
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow, TS)]
#[ts(export)]
pub struct CheckView {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: String,
}

/// The checks of the head commit of the item, by name.
pub async fn load_checks(
    db: impl PgExecutor<'_>,
    item: &MirrorItem,
) -> sqlx::Result<Vec<CheckView>> {
    sqlx::query_as(
        "SELECT name, coalesce(status, '') AS status, conclusion, coalesce(url, '') AS url \
         FROM mirror_checks WHERE item_id = $1 AND sha = $2 ORDER BY name",
    )
    .bind(item.id)
    .bind(&item.head_sha)
    .fetch_all(db)
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum OtherPullState {
    Open,
    Draft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct OtherPull {
    pub number: i64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub state: OtherPullState,
}

#[derive(FromRow)]
struct OtherPullRow {
    number: i32,
    title: String,
    url: String,
    author: String,
    draft: bool,
}

/// The open pull requests of the repository that close the issue, except the ticket's own.
pub async fn load_other_pulls(
    db: impl PgExecutor<'_>,
    workspace: i64,
    repo: &str,
    issue: i64,
    except: Option<i64>,
) -> sqlx::Result<Vec<OtherPull>> {
    let rows: Vec<OtherPullRow> = sqlx::query_as(
        "SELECT number, title, coalesce(url, '') AS url, coalesce(author, '') AS author, draft \
         FROM mirror_items \
         WHERE workspace_id = $1 AND repo = $2 AND kind = 'pr' AND state = 'open' AND gone_at IS NULL \
           AND closes @> $3::jsonb AND number <> $4 ORDER BY number",
    )
    .bind(workspace)
    .bind(repo)
    .bind(json!([issue]))
    .bind(i32::try_from(except.unwrap_or(0)).unwrap_or(0))
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| OtherPull {
            number: i64::from(row.number),
            title: row.title,
            url: row.url,
            author: row.author,
            state: if row.draft {
                OtherPullState::Draft
            } else {
                OtherPullState::Open
            },
        })
        .collect())
}

/// The adopted pull request of the ticket was closed on the forge.
pub async fn closed_by_adopted_pull(
    db: impl PgExecutor<'_>,
    stored: &StoredRecord,
) -> sqlx::Result<bool> {
    let source = &stored.record.source;
    let Some(adopted) = &source.adopted else {
        return Ok(false);
    };
    let item = load_item(db, stored.workspace, &source.repo, adopted.pr).await?;
    Ok(item.is_some_and(|item| item.state == "closed"))
}

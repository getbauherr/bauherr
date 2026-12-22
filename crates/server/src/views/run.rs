//! The run page: one run with its ticket, the parts of its prompt, pictures and health.

use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_core::record::schema::{SourceForge, TicketRecord};
use bauherr_core::runs::schema::{RunStatus, StoredContext};
use bauherr_core::runs::steps::StoredStep;
use bauherr_core::views::iso::iso;
use bauherr_core::views::run_health::{HealthRun, RunHealth, run_health};
use bauherr_core::views::stages::AGENT_SILENCE_MS;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use super::attachments::{AttachmentView, load_run_attachments};
use super::ticket_parts::{context_of, corrupt, dollars, load_item, pull_number_of};
use crate::store::events::read_events;
use crate::store::records::read_record;
use crate::store::runs::RunError;
use crate::store::{Result, StoreError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RunPart {
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RunTicket {
    #[serde(rename = "recordId")]
    #[ts(rename = "recordId")]
    pub record_id: i64,
    pub repo: String,
    pub number: i64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RunPull {
    pub number: i64,
    pub url: String,
    #[ts(type = "\"github\" | \"gitlab\"")]
    pub forge: SourceForge,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunPage {
    pub id: i64,
    pub stage: Stage,
    pub role: Role,
    pub status: RunStatus,
    pub leased_by: Option<String>,
    #[ts(type = "Array<import(\"../../core/run/steps\").RunStep>")]
    pub steps: Vec<StoredStep>,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub ticket: RunTicket,
    pub handoff: Option<String>,
    pub parts: Vec<RunPart>,
    pub cost_usd: Option<f64>,
    pub attachments: Vec<AttachmentView>,
    pub health: RunHealth,
    pub pull_request: Option<RunPull>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    record_id: i64,
    stage: String,
    role: String,
    status: String,
    leased_by: Option<String>,
    steps: Value,
    error: Option<String>,
    cost_micro_usd: Option<i64>,
    context: Option<Value>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    started_at: Option<DateTime<Utc>>,
    finished_at: Option<DateTime<Utc>>,
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn part(label: &str, detail: impl Into<String>) -> RunPart {
    RunPart {
        label: label.to_owned(),
        detail: detail.into(),
    }
}

fn parts_of(stage: Stage, record: &TicketRecord, context: Option<&StoredContext>) -> Vec<RunPart> {
    let mut parts = vec![
        part("Stage skill", stage.as_str()),
        part(
            "Record",
            format!(
                "goal, {}, {}",
                counted(record.criteria.len(), "criterion", "criteria"),
                counted(record.decisions.len(), "decision", "decisions")
            ),
        ),
        part("Result schema", stage.as_str()),
    ];
    if stage == Stage::Intake {
        parts.push(part(
            "Intake facts",
            "the issue, its comments, similar issues",
        ));
    }
    if let Some(context) = context {
        if context.agents_file.given {
            let detail = if context.agents_file.cut {
                "AGENTS.md, cut"
            } else {
                "AGENTS.md"
            };
            parts.push(part("Repository map", detail));
        }
        if let Some(memory) = context.memory.as_ref().filter(|memory| !memory.is_empty()) {
            let scopes: Vec<&str> = memory.iter().map(|part| part.scope.as_str()).collect();
            parts.push(part("Memory", scopes.join(", ")));
        }
        if !context.similar.is_empty() {
            parts.push(part("Similar tickets", context.similar.len().to_string()));
        }
    }
    parts
}

async fn session_connected(
    db: &mut PgConnection,
    workspace: i64,
    role: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM agent_sessions WHERE workspace_id = $1 AND role = $2 \
           AND disconnected_at IS NULL AND last_seen_at >= $3)",
    )
    .bind(workspace)
    .bind(role)
    .bind(now - TimeDelta::milliseconds(AGENT_SILENCE_MS))
    .fetch_one(db)
    .await
}

/// The page of a run of the Workspace; the cost only when `with_cost`. A run of another Workspace reads as
/// missing.
pub async fn run_page(
    db: &mut PgConnection,
    workspace: i64,
    run_id: i64,
    with_cost: bool,
    now: DateTime<Utc>,
) -> Result<RunPage> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, record_id, stage, role, status, leased_by, steps, error, cost_micro_usd, context, \
           created_at, updated_at, started_at, finished_at \
         FROM stage_runs WHERE id = $1 AND workspace_id = $2",
    )
    .bind(run_id)
    .bind(workspace)
    .fetch_optional(&mut *db)
    .await?;
    let row = row.ok_or_else(|| {
        StoreError::Run(RunError::RunNotFound(format!(
            "Run {run_id} does not exist: check the id."
        )))
    })?;
    let word = |what: &str| {
        corrupt(format!(
            "Run {} does not parse at {what}: repair the stored data.",
            row.id
        ))
    };
    let stage = Stage::from_word(&row.stage).ok_or_else(|| word("stage"))?;
    let role = Role::from_word(&row.role).ok_or_else(|| word("role"))?;
    let status = RunStatus::from_word(&row.status).ok_or_else(|| word("status"))?;
    let steps: Vec<StoredStep> =
        serde_json::from_value(row.steps.clone()).map_err(|_| word("steps"))?;
    let context = row
        .context
        .as_ref()
        .filter(|value| !value.is_null())
        .map(|value| context_of(row.id, value))
        .transpose()?;
    let stored = read_record(&mut *db, row.record_id).await?;
    let source = &stored.record.source;
    let issue = load_item(&mut *db, stored.workspace, &source.repo, source.number).await?;
    let connected = status == RunStatus::Queued
        && session_connected(db, stored.workspace, role.as_str(), now).await?;
    let health = run_health(
        &HealthRun {
            status,
            role: role.as_str(),
            error: row.error.as_deref(),
            updated_at: row.updated_at,
        },
        connected,
        now,
    );
    let events = read_events(&mut *db, row.record_id).await?;
    let pull_request = match pull_number_of(&stored, &events) {
        Some(number) => load_item(&mut *db, stored.workspace, &source.repo, number)
            .await?
            .filter(|item| !item.url.is_empty())
            .map(|item| RunPull {
                number,
                url: item.url,
                forge: source.forge,
            }),
        None => None,
    };
    let ended = matches!(
        status,
        RunStatus::Submitted | RunStatus::Failed | RunStatus::Expired
    );
    let handoff = (ended && stage == Stage::Build && !stored.record.handoff.is_empty())
        .then(|| stored.record.handoff.clone());
    Ok(RunPage {
        id: row.id,
        stage,
        role,
        status,
        leased_by: row.leased_by.clone(),
        steps,
        error: row.error.clone(),
        started_at: iso(&row.started_at.unwrap_or(row.created_at)),
        finished_at: row.finished_at.as_ref().map(iso),
        ticket: RunTicket {
            record_id: stored.id,
            repo: source.repo.clone(),
            number: source.number,
            title: issue.map_or_else(|| format!("#{}", source.number), |issue| issue.title),
        },
        handoff,
        parts: parts_of(stage, &stored.record, context.as_ref()),
        cost_usd: if with_cost {
            dollars(row.cost_micro_usd)
        } else {
            None
        },
        attachments: load_run_attachments(&mut *db, row.id).await?,
        health,
        pull_request,
    })
}

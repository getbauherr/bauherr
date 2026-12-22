//! The context a run is told besides its record: chosen at its first read and frozen in `stage_runs.context`,
//! so a second read of the pack names the same similar tickets and the same Memory.

use bauherr_core::events::{Closed, EventType, Stage};
use bauherr_core::intake::ItemKind;
use bauherr_core::retro::memory::{parts_for, run_stage_of};
use bauherr_core::runs::schema::{AgentsFile, DocumentScope, StoredContext, StoredMemory};
use bauherr_core::views::stages::{Ended, TERMINAL_EVENTS, closed_as_of, ended_of};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};

use super::{Result, ToolError};
use crate::mirror::search::similar_items;
use crate::store::memory::select_document_parts;
use crate::store::records::StoredRecord;
use crate::store::runs::Run;

pub const SIMILAR_TICKETS: i64 = 3;

/// The `AGENTS.md` of the repository as the Mirror holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackAgentsFile {
    pub text: String,
    pub cut: bool,
}

/// How the Ticket of a similar issue went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SimilarRecord {
    pub goal: String,
    /// `accepted`, `closed` or `open`.
    pub outcome: &'static str,
    pub reason: Option<Closed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackSimilar {
    pub number: i64,
    pub title: String,
    pub state: String,
    pub url: String,
    pub record: Option<SimilarRecord>,
}

#[derive(FromRow)]
struct SimilarRow {
    id: i64,
    number: i64,
    title: String,
    state: String,
    url: Option<String>,
    record_id: Option<i64>,
    goal: Option<String>,
    waiting_on: Option<String>,
    parked: Option<String>,
    terminal_type: Option<String>,
    terminal_reason: Option<String>,
}

fn similar_of(row: &SimilarRow) -> PackSimilar {
    let live = row.waiting_on.as_deref() != Some("nobody") || row.parked.is_some();
    let terminal = row.terminal_type.as_deref().and_then(EventType::from_word);
    let ended = if live { None } else { ended_of(terminal) };
    let reason = match ended {
        Some(Ended::Closed) => closed_as_of(terminal, row.terminal_reason.as_deref()),
        _ => None,
    };
    PackSimilar {
        number: row.number,
        title: row.title.clone(),
        state: row.state.clone(),
        url: row.url.clone().unwrap_or_default(),
        record: row.record_id.map(|_| SimilarRecord {
            goal: row.goal.clone().unwrap_or_default(),
            outcome: ended.map_or("open", Ended::as_str),
            reason,
        }),
    }
}

/// The similar tickets as they stand now, in the order they were chosen.
pub(super) async fn load_similar(
    conn: &mut PgConnection,
    wanted: &[i64],
) -> sqlx::Result<Vec<PackSimilar>> {
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let terminal: Vec<&str> = TERMINAL_EVENTS.iter().map(|event| event.as_str()).collect();
    let rows: Vec<SimilarRow> = sqlx::query_as(
        "SELECT i.id, i.number::bigint AS number, i.title, i.state, i.url, r.id AS record_id,
           r.data ->> 'goal' AS goal, r.waiting_on, r.parked,
           (SELECT e.type FROM events e WHERE e.record_id = r.id AND e.type = ANY($2)
             ORDER BY e.id DESC LIMIT 1) AS terminal_type,
           (SELECT e.data ->> 'reason' FROM events e WHERE e.record_id = r.id AND e.type = ANY($2)
             ORDER BY e.id DESC LIMIT 1) AS terminal_reason
         FROM mirror_items i
         LEFT JOIN records r ON r.workspace_id = i.workspace_id AND r.source_repo = i.repo
           AND r.source_number = i.number
         WHERE i.id = ANY($1)",
    )
    .bind(wanted)
    .bind(terminal)
    .fetch_all(conn)
    .await?;
    Ok(wanted
        .iter()
        .filter_map(|id| rows.iter().find(|row| row.id == *id))
        .map(similar_of)
        .collect())
}

pub(super) async fn load_agents_file(
    conn: &mut PgConnection,
    stored: &StoredRecord,
) -> sqlx::Result<Option<PackAgentsFile>> {
    let found: Option<(Option<String>, Option<bool>)> = sqlx::query_as(
        "SELECT agents_file, agents_file_cut FROM ticket_sources WHERE workspace_id = $1 AND repo = $2",
    )
    .bind(stored.workspace)
    .bind(&stored.record.source.repo)
    .fetch_optional(conn)
    .await?;
    Ok(found.and_then(|(text, cut)| {
        Some(PackAgentsFile {
            text: text?,
            cut: cut.unwrap_or(false),
        })
    }))
}

async fn select(
    conn: &mut PgConnection,
    run: &Run,
    stored: &StoredRecord,
) -> Result<StoredContext> {
    let agents = load_agents_file(&mut *conn, stored).await?;
    let (issue, product): (Option<i64>, i64) = sqlx::query_as(
        "SELECT i.id, r.product_id FROM records r
         LEFT JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo
           AND i.number = r.source_number AND i.kind = 'issue'
         WHERE r.id = $1",
    )
    .bind(stored.id)
    .fetch_one(&mut *conn)
    .await?;
    let similar = match issue {
        Some(issue) if run.stage == Stage::Brief => {
            similar_items(&mut *conn, issue, SIMILAR_TICKETS, Some(ItemKind::Issue)).await?
        }
        _ => Vec::new(),
    };
    let memory = match run_stage_of(run.stage, run.role) {
        Some(stage) => {
            select_document_parts(conn, stored.workspace, product, |body| {
                parts_for(body, stage)
            })
            .await?
        }
        None => Vec::new(),
    };
    let memory = memory.into_iter().filter_map(|part| {
        Some(StoredMemory {
            scope: DocumentScope::from_word(part.scope.as_str())?,
            text: part.text,
        })
    });
    Ok(StoredContext {
        similar: similar.iter().map(|hit| hit.id).collect(),
        memory: Some(memory.collect()),
        agents_file: AgentsFile {
            given: agents.is_some(),
            cut: agents.is_some_and(|file| file.cut),
        },
    })
}

/// The frozen context of the run; the first read chooses and stores it. Of two first reads at once, the
/// one that stored second answers what the first stored.
pub(super) async fn context_of(
    conn: &mut PgConnection,
    run: &Run,
    stored: &StoredRecord,
) -> Result<StoredContext> {
    if let Some(frozen) = &run.context {
        return serde_json::from_value(frozen.clone())
            .map_err(|error| ToolError::Internal(Box::new(error)));
    }
    let selected = select(&mut *conn, run, stored).await?;
    let kept: Option<i64> = sqlx::query_scalar(
        "UPDATE stage_runs SET context = $2, updated_at = now() WHERE id = $1 AND context IS NULL RETURNING id",
    )
    .bind(run.id)
    .bind(Json(&selected))
    .fetch_optional(&mut *conn)
    .await?;
    if kept.is_some() {
        return Ok(selected);
    }
    let Json(first) = sqlx::query_scalar("SELECT context FROM stage_runs WHERE id = $1")
        .bind(run.id)
        .fetch_one(conn)
        .await?;
    Ok(first)
}

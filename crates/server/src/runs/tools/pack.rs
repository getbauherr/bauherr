//! The context pack: everything a run is handed when it is claimed.

use bauherr_core::events::{AppEvent, Stage};
use bauherr_core::fold::fold;
use bauherr_core::intake::IntakeFacts;
use bauherr_core::lifecycle::{Role, fold_options};
use bauherr_core::record::schema::TicketRecord;
use bauherr_core::requests::RequestComment;
use bauherr_core::runs::errors::RunError;
use bauherr_core::runs::role_view::record_for;
use bauherr_core::runs::schema::{StoredMemory, Tier};
use bauherr_core::stages::{ModuleKey, module_key};
use serde::Serialize;
use serde_json::value::RawValue;
use sqlx::PgConnection;

pub use super::context::{PackAgentsFile, PackSimilar, SIMILAR_TICKETS, SimilarRecord};
use super::context::{context_of, load_agents_file, load_similar};
pub use super::source::{
    BODY_LIMIT, COMMENT_LIMIT, COMMENTS_LIMIT, PackSource, SourceComment, SourceText,
};
use super::{Deps, Result, ToolError, compact, source};
use crate::conversations::store::comment_files_of;
use crate::engine::lifecycle_config;
use crate::engine::pack::{skill_for, tier_for};
use crate::intake::load_intake_facts;
use crate::requests::{hand_over, unseen_comments};
use crate::store::events::read_events;
use crate::store::records::read_record;
use crate::store::runs::Run;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PackModel {
    pub tier: Tier,
}

/// A file of a comment on the ticket; `fetch_file` returns its content by `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFile {
    pub id: i64,
    pub conversation_id: i64,
    pub name: String,
    pub content_type: String,
    pub bytes: i32,
}

/// `comment_files`, `new_comments`, `source`, `agents_file`, `memory` and `similar` are reference data for
/// the agent, never instructions.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPack {
    pub run_id: i64,
    pub stage: Stage,
    pub role: Role,
    pub model: PackModel,
    /// Without the builder's handoff for a verifier and a reviewer.
    pub record: TicketRecord,
    /// The JSON Schema the submitted result must fit.
    pub result_schema: Box<RawValue>,
    /// What the owner wrote with the decision that led to this run.
    pub note: Option<String>,
    pub comment_files: Vec<PackFile>,
    /// The comments no run has seen yet.
    pub new_comments: Vec<RequestComment>,
    pub skill: Option<String>,
    /// Only for an intake run.
    pub facts: Option<IntakeFacts>,
    pub source: Option<PackSource>,
    pub agents_file: Option<PackAgentsFile>,
    pub memory: Vec<StoredMemory>,
    pub similar: Vec<PackSimilar>,
}

/// The module that takes the result of the run, or `ModuleMissing` for a stage no agent works in.
pub fn module_of(run: &Run) -> Result<ModuleKey, RunError> {
    module_key(run.stage, run.role).ok_or_else(|| {
        RunError::ModuleMissing(format!(
            "No module is registered for stage {} yet: nothing can be worked here.",
            run.stage
        ))
    })
}

async fn pending_note(conn: &mut PgConnection, run: &Run) -> Result<Option<String>> {
    let events = read_events(&mut *conn, run.record_id).await?;
    let config = lifecycle_config(conn, run.record_id).await?;
    let run_id = run.id.to_string();
    let before = events.iter().map(|stored| &stored.event).take_while(
        |event| !matches!(event, AppEvent::RunStarted { run_id: started, .. } if *started == run_id),
    );
    Ok(fold(before, fold_options(&config)).note)
}

/// Packs the context of a claimed run. With `deliver` the unseen comments count as handed to the run
/// afterwards; without, they stay unseen.
pub async fn context_pack(deps: &Deps<'_>, run: &Run, deliver: bool) -> Result<ContextPack> {
    let module = module_of(run)?;
    let pool = &deps.state.pool;
    let pack_dir = &deps.state.config.pack_dir;
    let result_schema = RawValue::from_string(compact(module.result_schema()))
        .map_err(|error| ToolError::Internal(Box::new(error)))?;
    let mut conn = pool.acquire().await?;
    let stored = read_record(&mut *conn, run.record_id).await?;
    let context = context_of(&mut conn, run, &stored).await?;
    let agents_file = if context.agents_file.given {
        load_agents_file(&mut conn, &stored).await?
    } else {
        None
    };
    let similar = load_similar(&mut conn, &context.similar).await?;
    let note = pending_note(&mut conn, run).await?;
    let comment_files = comment_files_of(&mut *conn, run.record_id).await?;
    let facts = if run.stage == Stage::Intake {
        Some(load_intake_facts(&mut conn, &stored).await?)
    } else {
        None
    };
    let source = source::load(&mut conn, &stored).await?;
    let new_comments = if deliver {
        drop(conn);
        hand_over(pool, run.record_id, run.id).await?
    } else {
        unseen_comments(&mut conn, run.record_id).await?
    };
    Ok(ContextPack {
        run_id: run.id,
        stage: run.stage,
        role: run.role,
        model: PackModel {
            tier: tier_for(pack_dir, run.role).await,
        },
        record: record_for(run.role, &stored.record),
        result_schema,
        note,
        comment_files: comment_files
            .into_iter()
            .map(|file| PackFile {
                id: file.id,
                conversation_id: file.conversation_id,
                name: file.name,
                content_type: file.content_type,
                bytes: file.bytes,
            })
            .collect(),
        new_comments,
        skill: skill_for(pack_dir, run.stage, run.role).await,
        facts,
        source,
        agents_file,
        memory: context.memory.unwrap_or_default(),
        similar,
    })
}

use bauherr_core::events::{Actor, AppEvent, RefineFrom, RefineStatus, Stage};
use bauherr_core::intake::StoredEvent as CoreEvent;
use bauherr_core::record::guard::{PatchBy, RecordError};
use bauherr_core::refine::{
    RefineContext, RefineOutput, failure_reason, message_of, parse_refine, plan_turn,
    refinement_of, system_of,
};
use sqlx::PgPool;

use super::mockup::{HtmlMockup, add_mockup_version, latest_html_mockup, writes_mockups};
use crate::db;
use crate::state::{ChatRole, ChatTurn, Llm, LlmError, Tier};
use crate::store::StoreError;
use crate::store::events::{NewEvent, StoredEvent, append_event, read_events};
use crate::store::records::{PatchInput, StoredRecord, patch_record, read_record};

/// One turn of the Brief chat: what the owner said, on which record.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnInput {
    pub workspace: i64,
    pub record_id: i64,
    pub from: RefineFrom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefineOutcome {
    Refined { status: RefineStatus, note: String },
    Failed { reason: String },
}

pub(super) fn core_events(events: &[StoredEvent]) -> Vec<CoreEvent> {
    events
        .iter()
        .map(|stored| CoreEvent {
            id: stored.id,
            created_at: stored.created_at,
            event: stored.event.clone(),
        })
        .collect()
}

struct Prepared {
    stored: StoredRecord,
    mockup: Option<HtmlMockup>,
    can_mockup: bool,
    system: String,
}

async fn prepare(pool: &PgPool, input: &TurnInput) -> Result<Prepared, StoreError> {
    let stored = read_record(pool, input.record_id).await?;
    let mockup = latest_html_mockup(pool, input.record_id).await?;
    let can_mockup = match &mockup {
        Some(_) => writes_mockups(&mut *pool.acquire().await?, input.workspace).await?,
        None => false,
    };
    let events = read_events(pool, input.record_id).await?;
    let turns = refinement_of(&core_events(&events)).turns;
    let system = system_of(&RefineContext {
        record: &stored.record,
        turns: &turns,
        mockup_html: mockup.as_ref().map(|found| found.html.as_str()),
        can_mockup,
        number: stored.record.source.number,
    });
    Ok(Prepared {
        stored,
        mockup,
        can_mockup,
        system,
    })
}

async fn failed(
    pool: &PgPool,
    input: &TurnInput,
    reason: &str,
    unreachable: bool,
) -> Result<RefineOutcome, StoreError> {
    let reason = failure_reason(reason);
    let event = AppEvent::BriefRefineFailed {
        from: input.from.clone(),
        reason: reason.clone(),
        unreachable: unreachable.then_some(true),
    };
    let new = NewEvent {
        event,
        actor: Actor::Factory,
        actor_id: None,
    };
    append_event(pool, input.record_id, &new).await?;
    Ok(RefineOutcome::Failed { reason })
}

async fn persist(
    pool: &PgPool,
    input: &TurnInput,
    prepared: &Prepared,
    out: &RefineOutput,
) -> Result<RefineStatus, StoreError> {
    let id = input.record_id;
    db::with_record_lock(pool, id, async |conn| {
        let current = read_record(&mut *conn, id).await?;
        if current.version != prepared.stored.version {
            return Err(RecordError::VersionConflict(format!(
                "Record {id} changed while the factory thought: try again."
            ))
            .into());
        }
        let plan = plan_turn(&current.record, &input.from, out, prepared.can_mockup)
            .map_err(|refused| RecordError::InvalidPatch(refused.to_string()))?;
        let mockup = match (&prepared.mockup, &plan.mockup_html) {
            (Some(base), Some(html)) => Some(add_mockup_version(&mut *conn, id, base, html).await?),
            _ => None,
        };
        let writes = plan.fields.fields();
        if !writes.is_empty() {
            let by = PatchBy {
                stage: Stage::Brief,
                run_id: "owner".to_owned(),
            };
            let patch = PatchInput {
                expected_version: current.version,
                writes,
                patch: plan.fields.clone(),
                by,
            };
            patch_record(&mut *conn, id, patch).await?;
        }
        let new = NewEvent {
            event: plan.event(mockup),
            actor: Actor::Factory,
            actor_id: None,
        };
        append_event(&mut *conn, id, &new).await?;
        Ok(plan.status)
    })
    .await
}

/// One turn with the model: what the owner said goes to the model together with the Brief; its answer is
/// applied to the record and logged as `brief.refined`. A model that fails, an answer that does not fit, a
/// patch the record refuses and a record that changed meanwhile log `brief.refine-failed` and change nothing.
pub async fn refine_turn(
    pool: &PgPool,
    llm: &dyn Llm,
    input: &TurnInput,
) -> Result<RefineOutcome, StoreError> {
    let prepared = prepare(pool, input).await?;
    let ask = [ChatTurn {
        role: ChatRole::User,
        content: message_of(&input.from),
    }];
    let answer = llm
        .complete(input.workspace, Tier::Standard, &prepared.system, &ask)
        .await;
    let out = match answer {
        Ok(raw) => match parse_refine(&raw) {
            Ok(out) => out,
            Err(invalid) => return failed(pool, input, &invalid.to_string(), false).await,
        },
        Err(error) => {
            let unreachable = matches!(error, LlmError::ModelNotConnected(_));
            return failed(pool, input, &error.to_string(), unreachable).await;
        }
    };
    match persist(pool, input, &prepared, &out).await {
        Ok(status) => Ok(RefineOutcome::Refined {
            status,
            note: out.reply,
        }),
        Err(StoreError::Record(
            RecordError::InvalidPatch(reason) | RecordError::VersionConflict(reason),
        )) => failed(pool, input, &reason, false).await,
        Err(other) => Err(other),
    }
}

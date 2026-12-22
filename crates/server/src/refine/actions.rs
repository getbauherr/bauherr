use bauherr_core::decisions::Person;
use bauherr_core::events::RefineStatus;
use bauherr_core::fold::fold;
use bauherr_core::limits::read::{Bound, Reader};
use bauherr_core::refine::{AnswerInput, PinInput};
use bauherr_core::stages::Effect;
use bauherr_core::state::FoldOptions;
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use ts_rs::TS;

use bauherr_core::record::guard::RecordError;

use super::RefineError;
use super::answer::{answer_decision, pin_comment, retry_source};
use super::turn::{RefineOutcome, TurnInput, refine_turn};
use crate::engine::{Decision, Engine};
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::store::StoreError;
use crate::store::events::read_events;
use crate::store::records::read_record;

const REWRITE_PREFIX: &str = "The owner answered in a way that changes the ticket";

/// What a refine action answers: a refusal sentence, or that the turn failed and can be retried.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RefineResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub failed: Option<bool>,
}

/// Who acts: the person and the Workspace they work in.
pub struct Actor<'a> {
    pub person: &'a Person,
    pub workspace: i64,
}

/// A Brief that came back to the owner shows its refined goal in the status comment of the issue.
pub async fn mirror_refined(
    pool: &PgPool,
    engine: &Engine,
    record_id: i64,
) -> Result<(), RefineError> {
    let events = read_events(pool, record_id).await?;
    let state = fold(
        events.iter().map(|stored| &stored.event),
        FoldOptions::default(),
    );
    if state.returned {
        engine.run_effects(record_id, &[Effect::Status]).await?;
    }
    Ok(())
}

async fn rewrite(
    state: &AppState,
    engine: &Engine,
    actor: &Actor<'_>,
    record_id: i64,
    note: &str,
) -> Result<(), RefineError> {
    let stored = read_record(&state.pool, record_id).await?;
    let decision = Decision {
        ask: "brief".to_owned(),
        choice: "request-changes".to_owned(),
        seq: stored.card.map_or(0, |card| card.seq),
        note: Some(format!("{REWRITE_PREFIX}: {note}")),
        ..Decision::default()
    };
    engine.decide(record_id, actor.person, &decision).await?;
    Ok(())
}

async fn turn_for(
    state: &AppState,
    engine: &Engine,
    actor: &Actor<'_>,
    record_id: i64,
    from: bauherr_core::events::RefineFrom,
) -> Result<RefineResult, RefineError> {
    let stored = read_record(&state.pool, record_id).await?;
    if stored.workspace != actor.workspace {
        return Err(StoreError::Record(RecordError::RecordNotFound(record_id.to_string())).into());
    }
    let input = TurnInput {
        workspace: stored.workspace,
        record_id,
        from,
    };
    match refine_turn(&state.pool, state.llm.as_ref(), &input).await? {
        RefineOutcome::Failed { .. } => {
            return Ok(RefineResult {
                failed: Some(true),
                ..RefineResult::default()
            });
        }
        RefineOutcome::Refined {
            status: RefineStatus::Rewrite,
            note,
        } => rewrite(state, engine, actor, record_id, &note).await?,
        RefineOutcome::Refined { .. } => mirror_refined(&state.pool, engine, record_id).await?,
    }
    Ok(RefineResult::default())
}

fn owned(state: &AppState, engine: &Engine, actor: &Actor<'_>) -> (AppState, Engine, Person, i64) {
    (
        state.clone(),
        engine.clone(),
        actor.person.clone(),
        actor.workspace,
    )
}

fn answered(outcome: Result<RefineResult, RefineError>) -> Result<RefineResult> {
    match outcome {
        Ok(result) => Ok(result),
        Err(error) if error.is_missing() => Err(ApiError::NotFound),
        Err(error) => match error.sentence() {
            Some(error) => Ok(RefineResult {
                error: Some(error),
                ..RefineResult::default()
            }),
            None => Err(ApiError::Internal(Box::new(error))),
        },
    }
}

async fn guarded<F>(call: F) -> Result<RefineResult>
where
    F: Future<Output = Result<RefineResult, RefineError>> + Send + 'static,
{
    let outcome = tokio::spawn(call)
        .await
        .map_err(|error| ApiError::Internal(Box::new(error)))?;
    answered(outcome)
}

/// The owner answers an open question of the Brief. `raw` is `{ recordId, decisionId, option | own, ref? }`;
/// input that does not fit is a missing ticket, as everywhere.
pub async fn answer_brief_question(
    state: &AppState,
    engine: &Engine,
    actor: &Actor<'_>,
    raw: &Value,
) -> Result<RefineResult> {
    let input = AnswerInput::parse(raw).map_err(|_| ApiError::NotFound)?;
    let (state, engine, person, workspace) = owned(state, engine, actor);
    guarded(async move {
        let actor = Actor {
            person: &person,
            workspace,
        };
        let from = answer_decision(&state.pool, &person, &input, state.clock.now()).await?;
        turn_for(&state, &engine, &actor, input.record_id, from).await
    })
    .await
}

/// The owner comments on a spot of the newest mockup. `raw` is `{ recordId, attachment, x, y, text }`.
pub async fn comment_on_mockup(
    state: &AppState,
    engine: &Engine,
    actor: &Actor<'_>,
    raw: &Value,
) -> Result<RefineResult> {
    let input = PinInput::parse(raw).map_err(|_| ApiError::NotFound)?;
    let (state, engine, person, workspace) = owned(state, engine, actor);
    guarded(async move {
        let actor = Actor {
            person: &person,
            workspace,
        };
        let from = pin_comment(&state.pool, &person, &input).await?;
        turn_for(&state, &engine, &actor, input.record_id, from).await
    })
    .await
}

fn retry_input(raw: &Value) -> Option<(i64, i64)> {
    let mut r = Reader::new();
    let read = |r: &mut Reader| {
        let d = r.object(Some(raw))?;
        let record_id = r.field(d, "recordId", |r, v| r.int(v, &[Bound::Above(0)]));
        let failed_id = r.field(d, "failedId", |r, v| r.int(v, &[Bound::Above(0)]));
        Some((record_id?, failed_id?))
    };
    let found = read(&mut r);
    r.finish(found).ok()
}

/// The owner runs a failed turn again. `raw` is `{ recordId, failedId }`.
pub async fn retry_refinement(
    state: &AppState,
    engine: &Engine,
    actor: &Actor<'_>,
    raw: &Value,
) -> Result<RefineResult> {
    let (record_id, failed_id) = retry_input(raw).ok_or(ApiError::NotFound)?;
    let (state, engine, person, workspace) = owned(state, engine, actor);
    guarded(async move {
        let actor = Actor {
            person: &person,
            workspace,
        };
        let from = retry_source(&state.pool, &person, record_id, failed_id).await?;
        turn_for(&state, &engine, &actor, record_id, from).await
    })
    .await
}

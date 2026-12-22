use bauherr_core::decisions::{Answers, DecisionError, Person, with_answers};
use bauherr_core::events::{RefineFrom, Stage};
use bauherr_core::record::guard::{PatchBy, RecordPatch};
use bauherr_core::record::schema::RecordField;
use bauherr_core::refine::{
    AnswerInput, PinInput, answer_from, assert_brief_open, open_decision, pin_from, refinement_of,
    retry_from,
};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use super::RefineError;
use super::mockup::latest_html_mockup;
use super::turn::core_events;
use crate::db;
use crate::store::events::read_events;
use crate::store::records::{PatchInput, StoredRecord, patch_record, read_record};

fn assert_open(stored: &StoredRecord, person: &Person) -> Result<(), DecisionError> {
    assert_brief_open(
        person,
        stored.workspace,
        stored.id,
        stored.card.as_ref().map(|card| card.shown.card),
    )
}

/// Stores the owner's answer on the open question and tells what the model is to be told.
pub async fn answer_decision(
    pool: &PgPool,
    person: &Person,
    input: &AnswerInput,
    now: DateTime<Utc>,
) -> Result<RefineFrom, RefineError> {
    db::with_record_lock(pool, input.record_id, async |conn| {
        let stored = read_record(&mut *conn, input.record_id).await?;
        assert_open(&stored, person)?;
        let decision = open_decision(&stored.record.decisions, input)?;
        let from = answer_from(decision, input);
        let pick = |text: &Option<String>| -> Answers {
            text.iter()
                .map(|text| (decision.id.clone(), text.clone()))
                .collect()
        };
        let decisions = with_answers(&stored.record, &pick(&input.option), &pick(&input.own), now);
        let patch = PatchInput {
            expected_version: stored.version,
            writes: vec![RecordField::Decisions],
            patch: RecordPatch {
                decisions: Some(decisions),
                ..RecordPatch::default()
            },
            by: PatchBy {
                stage: Stage::Brief,
                run_id: "owner".to_owned(),
            },
        };
        patch_record(&mut *conn, input.record_id, patch).await?;
        Ok(from)
    })
    .await
}

/// A comment on a spot of the newest mockup page.
pub async fn pin_comment(
    pool: &PgPool,
    person: &Person,
    input: &PinInput,
) -> Result<RefineFrom, RefineError> {
    let stored = read_record(pool, input.record_id).await?;
    assert_open(&stored, person)?;
    let latest = latest_html_mockup(pool, input.record_id).await?;
    let events = read_events(pool, input.record_id).await?;
    let pins = refinement_of(&core_events(&events)).pins;
    Ok(pin_from(input, latest.map(|found| found.id), &pins)?)
}

/// The source of a failed turn, to run it again.
pub async fn retry_source(
    pool: &PgPool,
    person: &Person,
    record_id: i64,
    failed_id: i64,
) -> Result<RefineFrom, RefineError> {
    let stored = read_record(pool, record_id).await?;
    assert_open(&stored, person)?;
    let events = read_events(pool, record_id).await?;
    Ok(retry_from(
        &refinement_of(&core_events(&events)).failed,
        failed_id,
    )?)
}

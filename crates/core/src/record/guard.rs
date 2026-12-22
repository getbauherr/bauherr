//! What a patch may change in a record, by the stage that writes it.

use super::schema::{
    Criterion, CriterionStatus, Decision, DroppedCriterion, Finding, Plan, ProposedRelation,
    RecordField, RecordSource, RecordType, ResultSummary, Risk, StateRow, TicketRecord,
    describe_issue, parse_record,
};
use crate::events::Stage;

/// A refusal of the record store; the sentence names the cause and the fix.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    #[error("{0}")]
    RecordNotFound(String),
    #[error("{0}")]
    CorruptRecord(String),
    #[error("{0}")]
    VersionConflict(String),
    #[error("{0}")]
    FieldNotWritable(String),
    #[error("{0}")]
    InvalidPatch(String),
    #[error("{0}")]
    StatusChangeNotAllowed(String),
    #[error("{0}")]
    ProofRequired(String),
    #[error("{0}")]
    CriteriaEditNotAllowed(String),
}

impl RecordError {
    /// Whether a run may read the sentence and submit again, instead of failing.
    pub fn is_refusal(&self) -> bool {
        !matches!(
            self,
            Self::RecordNotFound(_) | Self::CorruptRecord(_) | Self::VersionConflict(_)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchBy {
    pub stage: Stage,
    pub run_id: String,
}

/// The fields a patch sets; a field left `None` keeps its value, `Some(None)` clears it.
#[allow(clippy::option_option)]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordPatch {
    pub goal: Option<String>,
    pub kind: Option<RecordType>,
    pub source: Option<RecordSource>,
    pub criteria: Option<Vec<Criterion>>,
    pub dropped: Option<Vec<DroppedCriterion>>,
    pub constraints: Option<Vec<String>>,
    pub out_of_scope: Option<Vec<String>>,
    pub visible: Option<bool>,
    pub risk: Option<Option<Risk>>,
    pub decisions: Option<Vec<Decision>>,
    pub plan: Option<Plan>,
    pub relations: Option<Vec<ProposedRelation>>,
    pub shape: Option<String>,
    pub flow: Option<String>,
    pub state_table: Option<Vec<StateRow>>,
    pub findings: Option<Vec<Finding>>,
    pub handoff: Option<String>,
    pub result: Option<Option<ResultSummary>>,
}

impl RecordPatch {
    pub fn fields(&self) -> Vec<RecordField> {
        let set = [
            (self.goal.is_some(), RecordField::Goal),
            (self.kind.is_some(), RecordField::Type),
            (self.source.is_some(), RecordField::Source),
            (self.criteria.is_some(), RecordField::Criteria),
            (self.dropped.is_some(), RecordField::Dropped),
            (self.constraints.is_some(), RecordField::Constraints),
            (self.out_of_scope.is_some(), RecordField::OutOfScope),
            (self.visible.is_some(), RecordField::Visible),
            (self.risk.is_some(), RecordField::Risk),
            (self.decisions.is_some(), RecordField::Decisions),
            (self.plan.is_some(), RecordField::Plan),
            (self.relations.is_some(), RecordField::Relations),
            (self.shape.is_some(), RecordField::Shape),
            (self.flow.is_some(), RecordField::Flow),
            (self.state_table.is_some(), RecordField::StateTable),
            (self.findings.is_some(), RecordField::Findings),
            (self.handoff.is_some(), RecordField::Handoff),
            (self.result.is_some(), RecordField::Result),
        ];
        set.into_iter()
            .filter_map(|(given, field)| given.then_some(field))
            .collect()
    }

    fn over(self, record: &TicketRecord) -> TicketRecord {
        let current = record.clone();
        TicketRecord {
            v: current.v,
            goal: self.goal.unwrap_or(current.goal),
            kind: self.kind.unwrap_or(current.kind),
            source: self.source.unwrap_or(current.source),
            criteria: self.criteria.unwrap_or(current.criteria),
            dropped: self.dropped.unwrap_or(current.dropped),
            constraints: self.constraints.unwrap_or(current.constraints),
            out_of_scope: self.out_of_scope.unwrap_or(current.out_of_scope),
            visible: self.visible.unwrap_or(current.visible),
            risk: self.risk.unwrap_or(current.risk),
            decisions: self.decisions.unwrap_or(current.decisions),
            plan: self.plan.unwrap_or(current.plan),
            relations: self.relations.unwrap_or(current.relations),
            shape: self.shape.unwrap_or(current.shape),
            flow: self.flow.unwrap_or(current.flow),
            state_table: self.state_table.unwrap_or(current.state_table),
            findings: self.findings.unwrap_or(current.findings),
            handoff: self.handoff.unwrap_or(current.handoff),
            result: self.result.unwrap_or(current.result),
        }
    }
}

fn same_wording(a: &Criterion, b: &Criterion) -> bool {
    a.text == b.text && a.verify == b.verify
}

fn same_structure(before: &Criterion, after: &Criterion) -> bool {
    before.id == after.id && same_wording(before, after)
}

/// A rewritten Brief keeps the status and proof of every criterion whose wording did not change.
pub fn carry_over_verdicts(before: &[Criterion], after: Vec<Criterion>) -> Vec<Criterion> {
    let carried = |criterion: Criterion| match before.iter().find(|b| same_wording(b, &criterion)) {
        Some(same) if criterion.status == CriterionStatus::Open && criterion.proof.is_empty() => {
            Criterion {
                status: same.status,
                proof: same.proof.clone(),
                ..criterion
            }
        }
        _ => criterion,
    };
    after.into_iter().map(carried).collect()
}

fn check_status(
    before: Option<&Criterion>,
    after: &Criterion,
    by: &PatchBy,
) -> Result<(), RecordError> {
    let was = before.map_or(CriterionStatus::Open, |criterion| criterion.status);
    if after.status == was {
        return Ok(());
    }
    if by.stage != Stage::Verify {
        return Err(RecordError::StatusChangeNotAllowed(format!(
            "Criterion {} changes status in stage {}: only a verify run records criterion status; leave status as it is.",
            after.id, by.stage
        )));
    }
    if matches!(
        after.status,
        CriterionStatus::Met | CriterionStatus::Partial
    ) && after.proof.is_empty()
    {
        return Err(RecordError::ProofRequired(format!(
            "Criterion {} cannot become {} without proof: add at least one proof id in the same patch.",
            after.id, after.status
        )));
    }
    Ok(())
}

fn check_criteria(
    before: &[Criterion],
    after: &[Criterion],
    by: &PatchBy,
) -> Result<(), RecordError> {
    let structural = before.len() != after.len()
        || before
            .iter()
            .zip(after)
            .any(|(was, now)| !same_structure(was, now));
    if structural && by.stage != Stage::Brief {
        return Err(RecordError::CriteriaEditNotAllowed(format!(
            "Criteria are added or reworded in stage {}: only the brief stage edits them; record a finding instead.",
            by.stage
        )));
    }
    for criterion in after {
        let was = if by.stage == Stage::Brief {
            before.iter().find(|b| same_wording(b, criterion))
        } else {
            before.iter().find(|b| b.id == criterion.id)
        };
        check_status(was, criterion, by)?;
    }
    Ok(())
}

/// Refuses a patch that sets a field its writer did not declare.
pub fn check_writes(patch: &RecordPatch, writes: &[RecordField]) -> Result<(), RecordError> {
    let refused: Vec<&str> = patch
        .fields()
        .into_iter()
        .filter(|field| !writes.contains(field))
        .map(RecordField::as_str)
        .collect();
    if refused.is_empty() {
        return Ok(());
    }
    Err(RecordError::FieldNotWritable(format!(
        "Field {} is not in the writes of this patch: list it in writes, or leave it out of the patch.",
        refused.join(", ")
    )))
}

pub fn check_patch(
    current: &TicketRecord,
    next: &TicketRecord,
    by: &PatchBy,
) -> Result<(), RecordError> {
    if current.criteria == next.criteria {
        Ok(())
    } else {
        check_criteria(&current.criteria, &next.criteria, by)
    }
}

/// The record `id` after the patch, valid and inside the guard; the store checks writes and version first.
pub fn patched(
    id: i64,
    current: &TicketRecord,
    patch: RecordPatch,
    by: &PatchBy,
) -> Result<TicketRecord, RecordError> {
    let carried = match patch.criteria {
        Some(criteria) if by.stage == Stage::Brief => RecordPatch {
            criteria: Some(carry_over_verdicts(&current.criteria, criteria)),
            ..patch
        },
        _ => patch,
    };
    let merged = parse_record(&carried.over(current).to_value()).map_err(|issues| {
        RecordError::InvalidPatch(format!(
            "The patch makes record {id} invalid at {}: fix that field.",
            describe_issue(&issues)
        ))
    })?;
    check_patch(current, &merged, by)?;
    Ok(merged)
}

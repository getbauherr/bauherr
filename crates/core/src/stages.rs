//! The stage modules: what a run of each stage may submit, and what a submitted result does.

mod apply;
mod check;
mod results;

use serde::Serialize;
use serde_json::Value;

use crate::events::{AppEvent, CloseReason, Stage};
use crate::lifecycle::{Config, Role};
use crate::limits::read::{Issue, words};
use crate::record::guard::{RecordError, RecordPatch};
use crate::record::schema::{Criterion, Finding, RecordField, TicketRecord};
use crate::state::State;

pub use check::{
    HOME_PATH, NO_MOCKUP, NO_SHAPE, UNKNOWN_TICKET, brief_problems, state_table_problems,
};
pub use results::{
    BriefCriterion, BriefDecision, BriefResult, BuildResult, Built, DoneElsewhere, IntakeOutcome,
    IntakeResult, Question, ReviewResult, SelfCheck, VerifiedCriterion, VerifyResult,
    VerifyVerdict,
};

/// Something a run must fix before its result is taken: where, and what to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

impl From<Issue> for Problem {
    fn from(issue: Issue) -> Self {
        Self {
            path: issue.path_text(),
            message: issue.message,
        }
    }
}

/// A write to the forge that follows from a result or a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Effect {
    Question { body: String },
    Close { reason: CloseReason },
    Reopen,
    Status,
    Review { pr: i64, body: String },
}

words! {
    pub enum ModuleKey {
        Intake = "intake",
        Brief = "brief",
        Build = "build",
        Review = "review",
        Verify = "verify",
    }
}

/// The module that takes the result of a run, or `None` for the stages no agent works in.
pub fn module_key(stage: Stage, role: Role) -> Option<ModuleKey> {
    match (role, stage) {
        (Role::Reviewer, _) => Some(ModuleKey::Review),
        (_, Stage::Intake) => Some(ModuleKey::Intake),
        (_, Stage::Brief) => Some(ModuleKey::Brief),
        (_, Stage::Build) => Some(ModuleKey::Build),
        (_, Stage::Verify) => Some(ModuleKey::Verify),
        (_, Stage::Ship | Stage::Done) => None,
    }
}

/// `writes` are the record fields its patch may set; a `gated` result passes the gate first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Module {
    pub stage: Stage,
    pub role: Role,
    pub writes: &'static [RecordField],
    pub gated: bool,
}

impl ModuleKey {
    pub const fn module(self) -> Module {
        use RecordField as F;
        let (stage, role, writes, gated): (_, _, &[RecordField], _) = match self {
            Self::Intake => (Stage::Intake, Role::Builder, &[F::Type], false),
            Self::Brief => (
                Stage::Brief,
                Role::Builder,
                &[
                    F::Goal,
                    F::Criteria,
                    F::Dropped,
                    F::Constraints,
                    F::OutOfScope,
                    F::Visible,
                    F::Risk,
                    F::Decisions,
                    F::Plan,
                    F::Relations,
                    F::Shape,
                    F::Flow,
                    F::StateTable,
                ],
                false,
            ),
            Self::Build => (
                Stage::Build,
                Role::Builder,
                &[F::Handoff, F::Findings],
                false,
            ),
            Self::Review => (Stage::Verify, Role::Reviewer, &[F::Findings], true),
            Self::Verify => (
                Stage::Verify,
                Role::Verifier,
                &[F::Criteria, F::Findings, F::Result],
                true,
            ),
        };
        Module {
            stage,
            role,
            writes,
            gated,
        }
    }

    /// The JSON Schema of the result, as the run pack hands it to the agent.
    pub const fn result_schema(self) -> &'static str {
        match self {
            Self::Intake => include_str!("stages/schemas/intake.json"),
            Self::Brief => include_str!("stages/schemas/brief.json"),
            Self::Build => include_str!("stages/schemas/build.json"),
            Self::Review => include_str!("stages/schemas/review.json"),
            Self::Verify => include_str!("stages/schemas/verify.json"),
        }
    }
}

/// The sentences other parts of the core write for a result.
pub trait Texts {
    fn questions_body(&self, round: i64, questions: &[Question]) -> String;
    fn review_text(&self, head_sha: &str, findings: &[Finding], criteria: &[Criterion]) -> String;
}

pub struct ApplyContext<'a> {
    pub config: &'a Config,
    pub state: &'a State,
    pub texts: &'a dyn Texts,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Applied {
    pub patch: RecordPatch,
    pub events: Vec<AppEvent>,
    pub effects: Vec<Effect>,
}

/// A result as its module read it; it serializes as the run stores it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StageResult {
    Intake(IntakeResult),
    Brief(BriefResult),
    Build(BuildResult),
    Review(ReviewResult),
    Verify(VerifyResult),
}

/// Reads what a run submitted, or names every problem with its path.
pub fn parse_result(key: ModuleKey, raw: &Value) -> Result<StageResult, Vec<Problem>> {
    let read = match key {
        ModuleKey::Intake => results::intake(raw).map(StageResult::Intake),
        ModuleKey::Brief => results::brief(raw).map(StageResult::Brief),
        ModuleKey::Build => results::build(raw).map(StageResult::Build),
        ModuleKey::Review => results::review(raw).map(StageResult::Review),
        ModuleKey::Verify => results::verify(raw).map(StageResult::Verify),
    };
    read.map_err(|issues| issues.into_iter().map(Problem::from).collect())
}

/// The patch, events and forge effects of a result of run `run_id`.
pub fn apply(
    record: &TicketRecord,
    result: &StageResult,
    run_id: i64,
    context: &ApplyContext,
) -> Result<Applied, RecordError> {
    match result {
        StageResult::Intake(result) => Ok(apply::intake(result, context)),
        StageResult::Brief(result) => Ok(apply::brief(result, run_id)),
        StageResult::Build(result) => apply::build(record, result, run_id),
        StageResult::Review(result) => Ok(apply::review(record, result, run_id)),
        StageResult::Verify(result) => Ok(apply::verify(record, result, run_id, context)),
    }
}

//! The body of a Ticket: stored as JSON in `records.data`, with these field names and limits.

mod parse;
mod parts;

use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

use crate::events::CommentRole;
use crate::limits::js_number;
use crate::limits::read::{Issue, words};

pub use parse::{brief_ready, parse_record};
pub use parts::{
    read_changes, read_criterion_id, read_finding, read_outline, read_relation, read_risk,
    read_state_row, read_verify_by, text,
};

pub const PREVIEW_MAX: usize = 600;
pub const SHAPE_MAX: usize = 2000;
pub const OUTLINE_MAX: usize = 3000;

words! {
    pub enum RecordType {
        Bug = "bug",
        Change = "change",
        Question = "question",
        Chore = "chore",
    }
}

words! {
    pub enum SourceForge {
        Github = "github",
        Gitlab = "gitlab",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "SourceAdopted")]
pub struct Adopted {
    pub pr: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RecordSource {
    pub forge: SourceForge,
    pub repo: String,
    pub number: i64,
    pub reporter: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reporter_role: Option<CommentRole>,
    pub external: bool,
    pub backlog: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub adopted: Option<Adopted>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub readiness: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub alert: Option<String>,
}

words! {
    pub enum CriterionStatus {
        Open = "open",
        Met = "met",
        Partial = "partial",
        Missing = "missing",
        Waived = "waived",
    }
}

words! {
    pub enum VerifyKind {
        Test = "test",
        Command = "command",
        Screenshot = "screenshot",
        Manual = "manual",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct VerifyBy {
    pub kind: VerifyKind,
    pub how: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Criterion {
    pub id: String,
    pub text: String,
    pub verify: VerifyBy,
    pub status: CriterionStatus,
    pub proof: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DroppedCriterion {
    pub id: String,
    pub text: String,
    pub note: String,
}

words! {
    pub enum Door {
        OneWay = "one-way",
        TwoWay = "two-way",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Risk {
    pub door: Door,
    pub areas: Vec<String>,
    pub rollback: String,
}

words! {
    pub enum RelationKind {
        BlockedBy = "blocked-by",
        PartOf = "part-of",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ProposedRelation {
    #[serde(rename = "type")]
    pub kind: RelationKind,
    pub ticket: i64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DecisionOption {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview: Option<String>,
}

words! {
    pub enum DecidedBy {
        Owner = "owner",
        Factory = "factory",
    }
}

/// An open or answered question of the Brief; `answer`, `by` and `at` come together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "RecordDecision")]
pub struct Decision {
    pub id: String,
    pub question: String,
    pub options: Vec<DecisionOption>,
    pub recommended: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub answer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub by: Option<DecidedBy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub at: Option<String>,
}

words! {
    pub enum Axis {
        Spec = "spec",
        Standards = "standards",
        Security = "security",
    }
}

words! {
    pub enum EvidenceKind {
        Test = "test",
        Repro = "repro",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Evidence {
    pub kind: EvidenceKind,
    pub pointer: String,
}

words! {
    pub enum FindingStatus {
        Open = "open",
        Fixing = "fixing",
        Fixed = "fixed",
        Invalid = "invalid",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "RecordFinding")]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub axis: Axis,
    pub text: String,
    pub evidence: Evidence,
    pub status: FindingStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub follow_up: Option<bool>,
}

impl Finding {
    /// Open or being fixed, and not left for a follow-up.
    pub fn is_live(&self) -> bool {
        matches!(self.status, FindingStatus::Open | FindingStatus::Fixing)
            && self.follow_up != Some(true)
    }
}

words! {
    pub enum StateOutcome {
        Done = "done",
        Failed = "failed",
        Retried = "retried",
        GivenUp = "given-up",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StateRow {
    pub step: String,
    pub outcome: StateOutcome,
    pub test: String,
}

words! {
    pub enum ChangeTag {
        Visible = "visible",
        Behaviour = "behaviour",
        Internal = "internal",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "ResultChange")]
pub struct Change {
    pub text: String,
    pub tag: ChangeTag,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, TS)]
#[ts(export, rename = "ResultCost")]
pub struct Cost {
    #[serde(serialize_with = "js_number")]
    pub usd: f64,
    pub runs: i64,
    pub minutes: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ResultSummary {
    pub changes: Vec<Change>,
    pub walkthrough: Vec<String>,
    pub not_verified: Vec<String>,
    pub outline: Option<String>,
    pub cost: Cost,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, TS)]
#[ts(export, rename = "RecordPlan")]
pub struct Plan {
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TicketRecord {
    pub v: u8,
    pub goal: String,
    #[serde(rename = "type")]
    pub kind: RecordType,
    pub source: RecordSource,
    pub criteria: Vec<Criterion>,
    pub dropped: Vec<DroppedCriterion>,
    pub constraints: Vec<String>,
    pub out_of_scope: Vec<String>,
    pub visible: bool,
    pub risk: Option<Risk>,
    pub decisions: Vec<Decision>,
    pub plan: Plan,
    pub relations: Vec<ProposedRelation>,
    pub shape: String,
    pub flow: String,
    pub state_table: Vec<StateRow>,
    pub findings: Vec<Finding>,
    pub handoff: String,
    pub result: Option<ResultSummary>,
}

words! {
    pub enum RecordField {
        V = "v",
        Goal = "goal",
        Type = "type",
        Source = "source",
        Criteria = "criteria",
        Dropped = "dropped",
        Constraints = "constraints",
        OutOfScope = "outOfScope",
        Visible = "visible",
        Risk = "risk",
        Decisions = "decisions",
        Plan = "plan",
        Relations = "relations",
        Shape = "shape",
        Flow = "flow",
        StateTable = "stateTable",
        Findings = "findings",
        Handoff = "handoff",
        Result = "result",
    }
}

pub fn empty_record(source: RecordSource, kind: RecordType) -> TicketRecord {
    TicketRecord {
        v: 1,
        goal: String::new(),
        kind,
        source,
        criteria: Vec::new(),
        dropped: Vec::new(),
        constraints: Vec::new(),
        out_of_scope: Vec::new(),
        visible: false,
        risk: None,
        decisions: Vec::new(),
        plan: Plan::default(),
        relations: Vec::new(),
        shape: String::new(),
        flow: String::new(),
        state_table: Vec::new(),
        findings: Vec::new(),
        handoff: String::new(),
        result: None,
    }
}

/// The first issue as a sentence part: `path: message`, with `(root)` for the value itself.
pub fn describe_issue(issues: &[Issue]) -> String {
    match issues.first() {
        Some(issue) if issue.path.is_empty() => format!("(root): {}", issue.message),
        Some(issue) => format!("{}: {}", issue.path_text(), issue.message),
        None => "unknown".to_owned(),
    }
}

impl TicketRecord {
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// The findings of the record with each reported one replacing its earlier self, new ones last.
pub fn merge_findings(record: &TicketRecord, reported: &[Finding]) -> Vec<Finding> {
    let latest = |id: &str| reported.iter().rfind(|finding| finding.id == id);
    let kept = record
        .findings
        .iter()
        .map(|finding| latest(&finding.id).unwrap_or(finding).clone());
    let known = |id: &str| record.findings.iter().any(|finding| finding.id == id);
    kept.chain(
        reported
            .iter()
            .filter(|finding| !known(&finding.id))
            .cloned(),
    )
    .collect()
}

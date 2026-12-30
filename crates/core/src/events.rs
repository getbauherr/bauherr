//! The event log's vocabulary: every event is stored as `{type, data}` with these field names.

mod parse;
mod parts;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::limits::js_number;
use crate::limits::read::{Issue, words};

pub use parse::parse_event;
pub use parts::{is_ref, read_mark, read_suggestion};

words! {
    pub enum Stage {
        Intake = "intake",
        Brief = "brief",
        Build = "build",
        Verify = "verify",
        Ship = "ship",
        Done = "done",
    }
}

words! {
    pub enum Actor {
        Owner = "owner",
        Factory = "factory",
        Agent = "agent",
        Reporter = "reporter",
    }
}

words! {
    pub enum SuggestedChoice {
        DropCriteria = "drop-criteria",
        AcceptAnyway = "accept-anyway",
        BackToBrief = "back-to-brief",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "CardSuggestion")]
pub struct Suggestion {
    pub choice: SuggestedChoice,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub criteria: Option<Vec<String>>,
}

words! {
    pub enum WriteKind {
        StageLabel = "stage-label",
        StatusComment = "status-comment",
        Question = "question",
        Merge = "merge",
        Close = "close",
        PullRequest = "pull-request",
        Review = "review",
        Reopen = "reopen",
        RelationAdd = "relation-add",
        RelationRemove = "relation-remove",
        Comment = "comment",
        UpdateBranch = "update-branch",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Target {
    pub repo: String,
    pub number: i64,
}

words! {
    pub enum RefineKind {
        Answer = "answer",
        Own = "own",
        Pin = "pin",
    }
}

words! {
    pub enum RefineStatus {
        Ask = "ask",
        Done = "done",
        Rewrite = "rewrite",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RefinePin {
    pub n: i64,
    pub attachment: i64,
    #[serde(serialize_with = "js_number")]
    pub x: f64,
    #[serde(serialize_with = "js_number")]
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RefineFrom {
    pub kind: RefineKind,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decision_id: Option<String>,
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pin: Option<RefinePin>,
}

words! {
    pub enum MarkPart {
        Goal = "goal",
        Mockups = "mockups",
        Flow = "flow",
        Criteria = "criteria",
        Plan = "plan",
        Risk = "risk",
        Out = "out",
    }
}

words! {
    pub enum MarkKind {
        Changed = "changed",
        Added = "added",
        Removed = "removed",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "RefineMark")]
pub struct Mark {
    pub part: MarkPart,
    #[serde(rename = "ref")]
    pub reference: String,
    pub kind: MarkKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub old: Option<String>,
}

words! {
    pub enum CloseReason {
        Completed = "completed",
        NotPlanned = "not_planned",
        Duplicate = "duplicate",
    }
}

words! {
    /// Why a Ticket is closed: the first four come from intake, the rest from the owner or the forge.
    pub enum Closed {
        Duplicate = "duplicate",
        NotPlanned = "not-planned",
        NotABug = "not-a-bug",
        Answered = "answered",
        Discarded = "discarded",
        ClosedOnForge = "closed-on-forge",
        Archived = "archived",
    }
}

words! {
    pub enum ApprovedBy {
        Owner = "owner",
        Rule = "rule",
    }
}

words! {
    pub enum StallReason {
        Failed = "failed",
        Overdue = "overdue",
    }
}

words! {
    pub enum CommentRole {
        ProductOwner = "product-owner",
        Bauherr = "bauherr",
    }
}

/// A forge write that waits for its turn; `held` keeps it back until the owner releases it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Deferred {
    Question {
        target: Target,
        body: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        held: Option<bool>,
    },
    Close {
        target: Target,
        reason: CloseReason,
        #[serde(skip_serializing_if = "Option::is_none")]
        held: Option<bool>,
    },
    Review {
        target: Target,
        body: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        held: Option<bool>,
    },
    StatusComment {
        target: Target,
        #[serde(skip_serializing_if = "Option::is_none")]
        held: Option<bool>,
    },
    Reopen {
        target: Target,
        #[serde(skip_serializing_if = "Option::is_none")]
        held: Option<bool>,
    },
}

/// The facts an automatic acceptance rested on; `door` is always `two-way`, `checks` always `passed`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoAccepted {
    pub door: &'static str,
    pub criteria_met: i64,
    pub criteria_total: i64,
    pub checks: &'static str,
    #[serde(serialize_with = "js_number")]
    pub send_back_percent: f64,
    #[serde(serialize_with = "js_number")]
    pub max_send_back_percent: f64,
}

impl AutoAccepted {
    pub const DOOR: &'static str = "two-way";
    pub const CHECKS: &'static str = "passed";
}

macro_rules! events {
    ($($word:literal $variant:ident { $($(#[$attr:meta])* $field:ident: $kind:ty),* $(,)? })+) => {
        #[derive(Debug, Clone, PartialEq, Serialize)]
        #[serde(tag = "type", content = "data")]
        pub enum AppEvent {
            $(
                #[serde(rename = $word, rename_all = "camelCase")]
                $variant { $($(#[$attr])* $field: $kind),* }
            ),+
        }

        words! {
            pub enum EventType {
                $($variant = $word),+
            }
        }

        impl AppEvent {
            pub const fn kind(&self) -> EventType {
                match self {
                    $(Self::$variant { .. } => EventType::$variant),+
                }
            }
        }
    };
}

events! {
    "intake.accepted" IntakeAccepted {}
    "intake.asked" IntakeAsked { round: i64 }
    "reporter.replied" ReporterReplied {}
    "reporter.reminded" ReporterReminded {}
    "reporter.silent" ReporterSilent {}
    "intake.closed" IntakeClosed { reason: Closed }
    "intake.disputed" IntakeDisputed {}
    "run.started" RunStarted { stage: Stage, run_id: String, fingerprint: String }
    "run.failed" RunFailed { stage: Stage, run_id: String, reason: String }
    "run.released" RunReleased { stage: Stage, run_id: String }
    "run.expired" RunExpired { stage: Stage, run_id: String, reason: String }
    "brief.submitted" BriefSubmitted { run_id: String }
    "brief.approved" BriefApproved { by: ApprovedBy }
    "brief.changes-requested" BriefChangesRequested { note: String }
    "brief.discarded" BriefDiscarded {}
    "brief.refined" BriefRefined {
        from: RefineFrom,
        reply: String,
        status: RefineStatus,
        topics: Vec<String>,
        refs: Vec<String>,
        marks: Vec<Mark>,
        changes: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        asked: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mockup: Option<i64>,
    }
    "brief.refine-failed" BriefRefineFailed {
        from: RefineFrom,
        reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        unreachable: Option<bool>,
    }
    "build.submitted" BuildSubmitted { run_id: String, patch_id: String, head_sha: String, pr: i64 }
    "build.already-done" BuildAlreadyDone { run_id: String, by: String, evidence: String }
    "ticket.done-elsewhere" TicketDoneElsewhere {}
    "pull.adopted" PullAdopted { pr: i64, head_sha: String, patch_id: String }
    "pull.conflicted" PullConflicted { patch_id: String, base: String }
    "pull.updated" PullUpdated { patch_id: String, head_sha: String }
    "checks.finished" ChecksFinished { patch_id: String, passed: bool }
    "review.submitted" ReviewSubmitted { run_id: String, patch_id: String, head_sha: String, findings: i64 }
    "verify.passed" VerifyPassed { run_id: String, patch_id: String, head_sha: String }
    "verify.changes" VerifyChanges { run_id: String, patch_id: String }
    "ship.merged" ShipMerged { sha: String }
    "ship.deployed" ShipDeployed {}
    "ship.deploy-stalled" ShipDeployStalled { reason: StallReason, checks: Vec<String> }
    "result.accepted" ResultAccepted {
        #[serde(skip_serializing_if = "Option::is_none")]
        auto: Option<AutoAccepted>,
    }
    "result.sent-back" ResultSentBack { note: String }
    "production.approved" ProductionApproved {}
    "production.held" ProductionHeld {}
    "owner.note" OwnerNote { note: String }
    "request.commented" RequestCommented {
        message_id: i64,
        author: String,
        role: CommentRole,
        text: String,
        files: i64,
    }
    "run.comments.delivered" RunCommentsDelivered { run_id: String, through: i64, count: i64 }
    "ticket.closed" TicketClosed {
        reason: Closed,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    }
    "ticket.restored" TicketRestored {}
    "ticket.blocked" TicketBlocked { reason: Option<String> }
    "criteria.dropped" CriteriaDropped { criteria: Vec<String>, note: String }
    "verify.overridden" VerifyOverridden { patch_id: String, head_sha: String }
    "question.asked" QuestionAsked {
        reason: String,
        options: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        suggestion: Option<Suggestion>,
    }
    "question.answered" QuestionAnswered { option: String }
    "forge.write.started" ForgeWriteStarted { kind: WriteKind, target: Target }
    "forge.write.done" ForgeWriteDone { kind: WriteKind, target: Target }
    "forge.write.failed" ForgeWriteFailed { kind: WriteKind, target: Target, reason: String }
    "forge.write.deferred" ForgeWriteDeferred {
        #[serde(flatten)]
        write: Deferred,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid event: {}", describe(.issues))]
pub struct EventError {
    pub issues: Vec<Issue>,
}

fn describe(issues: &[Issue]) -> String {
    let lines: Vec<String> = issues
        .iter()
        .map(|issue| format!("{}: {}", issue.path_text(), issue.message))
        .collect();
    lines.join("; ")
}

impl AppEvent {
    /// The `data` column of the stored event.
    pub fn data(&self) -> Value {
        match serde_json::to_value(self) {
            Ok(Value::Object(mut stored)) => stored.remove("data").unwrap_or_default(),
            _ => Value::Null,
        }
    }

    /// The event as the log takes it: trimmed and inside every limit, or the issues.
    pub fn checked(&self) -> Result<Self, EventError> {
        parse_event(self.kind().as_str(), Some(&self.data()))
    }
}

impl<'de> Deserialize<'de> for AppEvent {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Stored {
            #[serde(rename = "type")]
            kind: String,
            data: Option<Value>,
        }
        let stored = Stored::deserialize(deserializer)?;
        parse_event(&stored.kind, stored.data.as_ref()).map_err(serde::de::Error::custom)
    }
}

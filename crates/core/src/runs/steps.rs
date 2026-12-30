//! The steps an agent reports while it works, and the criteria it checks off.

use std::collections::BTreeMap;
use ts_rs::TS;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::limits::read::{Bound, Issue, Reader, Text, is_numbered, words};
use crate::limits::{utf16_len, utf16_prefix};

pub const STEP_OUTPUT_MAX: usize = 4096;
pub const STEP_TEXT_MAX: usize = 500;
pub const STEP_FILES_MAX: usize = 20;
pub const CHECKS_MAX: usize = 7;

words! {
    pub enum StepKind {
        Thinking = "thinking",
        Read = "read",
        Edit = "edit",
        Command = "command",
        Test = "test",
        Error = "error",
        Question = "question",
        Steer = "steer",
        Note = "note",
    }
}

words! {
    pub enum StepStatus {
        Running = "running",
        Done = "done",
        Failed = "failed",
    }
}

words! {
    pub enum CheckStatus {
        Met = "met",
        Open = "open",
    }
}

/// criterion id to what the agent says about it
pub type CriteriaChecks = BTreeMap<String, CheckStatus>;

/// A step as stored in `stage_runs.steps`; steps stored before kinds existed carry only `at` and `text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "RunStep")]
#[serde(rename_all = "camelCase")]
pub struct StoredStep {
    pub at: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<StepKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan_step: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub status: Option<StepStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub files: Option<Vec<String>>,
}

/// A step as a heartbeat gives it: a plain sentence or a typed object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepInput {
    Text(String),
    Typed {
        text: String,
        kind: StepKind,
        plan_step: Option<i64>,
        output: Option<String>,
        status: Option<StepStatus>,
        files: Option<Vec<String>>,
    },
}

const STEP_TEXT: Text = Text::ID.max(STEP_TEXT_MAX);
const STEP_FILE: Text = Text::ID.max(200);

fn tail(output: &str) -> String {
    let total = utf16_len(output);
    if total <= STEP_OUTPUT_MAX {
        return output.to_owned();
    }
    let skipped = utf16_prefix(output, total - STEP_OUTPUT_MAX).len();
    output[skipped..].to_owned()
}

fn read_typed(r: &mut Reader, value: Option<&Value>) -> Option<StepInput> {
    let d = r.object(value)?;
    let text = r.field(d, "text", |r, v| r.text(v, STEP_TEXT));
    let kind = r.field(d, "kind", |r, v| {
        r.optional(v, |r, v| r.choice(v, StepKind::WORDS))
    });
    let plan_step = r.field(d, "planStep", |r, v| {
        r.optional(v, |r, v| r.int(v, &[Bound::Min(1), Bound::Max(99)]))
    });
    let output = r.field(d, "output", |r, v| {
        r.optional(v, |r, v| r.text(v, Text::ANY))
    });
    let status = r.field(d, "status", |r, v| {
        r.optional(v, |r, v| r.choice(v, StepStatus::WORDS))
    });
    let files = r.field(d, "files", |r, v| {
        r.optional(v, |r, v| r.texts(v, 0, Some(STEP_FILES_MAX), STEP_FILE))
    });
    r.strict(
        d,
        &["text", "kind", "planStep", "output", "status", "files"],
    );
    Some(StepInput::Typed {
        text: text?,
        kind: kind?.unwrap_or(StepKind::Note),
        plan_step: plan_step?,
        output: output?.map(|output| tail(&output)),
        status: status?,
        files: files?,
    })
}

/// Reads a heartbeat's `step`: a sentence of 1 to 500 characters or a strict typed object. A value of
/// neither kind is one issue without a reason, as a union reports it.
pub fn read_step(value: &Value) -> Result<StepInput, Vec<Issue>> {
    let mut r = Reader::new();
    let step = if value.is_string() {
        r.text(Some(value), STEP_TEXT).map(StepInput::Text)
    } else {
        read_typed(&mut r, Some(value))
    };
    if !r.sound_since(0) {
        return Err(vec![Issue {
            path: Vec::new(),
            message: "Invalid input".to_owned(),
        }]);
    }
    r.finish(step)
}

/// The step as stored: a plain sentence keeps no kind, so readers treat it as a note.
pub fn step_of(input: StepInput, at: &str) -> StoredStep {
    match input {
        StepInput::Text(text) => StoredStep {
            at: at.to_owned(),
            text,
            kind: None,
            plan_step: None,
            output: None,
            status: None,
            files: None,
        },
        StepInput::Typed {
            text,
            kind,
            plan_step,
            output,
            status,
            files,
        } => StoredStep {
            at: at.to_owned(),
            text,
            kind: Some(kind),
            plan_step,
            output,
            status,
            files,
        },
    }
}

pub fn kind_of(step: &StoredStep) -> StepKind {
    step.kind.unwrap_or(StepKind::Note)
}

fn read_check(r: &mut Reader, value: Option<&Value>) -> Option<(String, CheckStatus)> {
    let d = r.object(value)?;
    let id = r.field(d, "id", |r, v| {
        r.matching(v, Text::ANY, |id| is_numbered(id, "c"), "/^c[1-9][0-9]*$/")
    });
    let status = r.field(d, "status", |r, v| r.choice(v, CheckStatus::WORDS));
    r.strict(d, &["id", "status"]);
    Some((id?, status?))
}

/// Reads a heartbeat's `criteria`: at most 7 `{id, status}` pairs, turned into a map (a later pair wins).
pub fn read_checks(value: &Value) -> Result<CriteriaChecks, Vec<Issue>> {
    let mut r = Reader::new();
    let checks = r.list(Some(value), 0, Some(CHECKS_MAX), read_check);
    r.finish(checks.map(|pairs| pairs.into_iter().collect()))
}

words! {
    pub enum PlanState {
        Done = "done",
        Current = "current",
        Open = "open",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanStepView {
    pub text: String,
    pub state: PlanState,
}

/// Plan steps before the furthest one the run reported are done; all are once the run finished.
pub fn plan_progress(plan: &[String], steps: &[StoredStep], finished: bool) -> Vec<PlanStepView> {
    let reached = steps
        .iter()
        .map(|step| step.plan_step.unwrap_or(0))
        .fold(0, i64::max);
    plan.iter()
        .zip(1_i64..)
        .map(|(text, number)| {
            let state = if finished || number < reached {
                PlanState::Done
            } else if number == reached {
                PlanState::Current
            } else {
                PlanState::Open
            };
            PlanStepView {
                text: text.clone(),
                state,
            }
        })
        .collect()
}

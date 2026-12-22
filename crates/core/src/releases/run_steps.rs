//! The steps of a release run, their labels and the question a failed run asks.

use serde::{Deserialize, Serialize};

use crate::limits::read::words;

words! {
    pub enum StepId {
        Tag = "tag",
        Deploy = "deploy",
        Wait = "wait",
        Check = "check",
        Publish = "publish",
        Tell = "tell",
    }
}

pub const STEP_IDS: [StepId; 6] = [
    StepId::Tag,
    StepId::Deploy,
    StepId::Wait,
    StepId::Check,
    StepId::Publish,
    StepId::Tell,
];

words! {
    pub enum StepStatus {
        Todo = "todo",
        Done = "done",
        Failed = "failed",
    }
}

words! {
    pub enum RunState {
        Running = "running",
        Failed = "failed",
        Done = "done",
        Abandoned = "abandoned",
    }
}

words! {
    pub enum RunOption {
        CheckAgain = "check-again",
        ReleaseFixedLater = "release-fixed-later",
    }
}

pub const OPTIONS: [RunOption; 2] = [RunOption::CheckAgain, RunOption::ReleaseFixedLater];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: StepId,
    pub status: StepStatus,
    pub link: Option<String>,
    pub detail: Option<String>,
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketRef {
    pub record_id: i64,
    pub number: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseRun {
    pub id: i64,
    pub workspace: i64,
    pub product: i64,
    pub version: String,
    pub sha: String,
    pub state: RunState,
    pub steps: Vec<Step>,
    pub body: String,
    pub tickets: Vec<TicketRef>,
    pub forge_release: Option<String>,
    pub failure: Option<String>,
}

/// The six steps of a new run, none done.
pub fn new_steps() -> Vec<Step> {
    STEP_IDS
        .iter()
        .map(|id| Step {
            id: *id,
            status: StepStatus::Todo,
            link: None,
            detail: None,
            at: None,
            started: None,
        })
        .collect()
}

/// Whether the release notes are published: later a run can only be checked again, not given up.
pub fn is_published(steps: &[Step]) -> bool {
    steps
        .iter()
        .any(|step| step.id == StepId::Publish && step.status == StepStatus::Done)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunQuestion {
    pub text: String,
    pub options: Vec<RunOption>,
}

/// What a failed run asks the owner; `None` for a run that has not failed.
pub fn question_of(run: &ReleaseRun) -> Option<RunQuestion> {
    if run.state != RunState::Failed {
        return None;
    }
    let options = if is_published(&run.steps) {
        vec![RunOption::CheckAgain]
    } else {
        OPTIONS.to_vec()
    };
    Some(RunQuestion {
        text: format!(
            "Releasing {} stopped: {}",
            run.version,
            run.failure.as_deref().unwrap_or("a step failed")
        ),
        options,
    })
}

/// The sentence that tells what a step did, with the build's first seven characters.
pub fn step_label(id: StepId, version: &str, sha: &str) -> String {
    let commit: String = sha.chars().take(7).collect();
    match id {
        StepId::Tag => format!("Tag {version} and a draft release created"),
        StepId::Deploy => format!("Production deploy started with build {commit}"),
        StepId::Wait => "Waiting for the production deploy to finish".to_owned(),
        StepId::Check => format!("Production reports {commit}"),
        StepId::Publish => "Release notes published".to_owned(),
        StepId::Tell => "Requesters told their change is live".to_owned(),
    }
}

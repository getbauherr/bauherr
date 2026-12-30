use bauherr_core::releases::run_steps::{
    ReleaseRun, RunOption, RunState, STEP_IDS, StepId, StepStatus, question_of, step_label,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use super::ProductAt;
use super::ready::{Proposal, ready_to_release};
use super::run_store::open_run;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "lowercase")]
pub enum StepShown {
    Done,
    /// The first open step of a running run.
    Doing,
    Todo,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RunStepView {
    pub id: StepId,
    pub label: String,
    pub status: StepShown,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct QuestionView {
    pub text: String,
    pub options: Vec<RunOption>,
}

/// A release run as the releases page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ReleaseRunView {
    pub id: i64,
    pub version: String,
    pub state: RunState,
    pub steps: Vec<RunStepView>,
    /// What a failed run asks the owner.
    pub question: Option<QuestionView>,
}

/// The release control of a Product: the proposed version, why it cannot be released, and the open run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ReleasePanel {
    pub proposal: Proposal,
    pub refusal: Option<String>,
    pub sha: String,
    pub since: Option<String>,
    pub changes: usize,
    pub run: Option<ReleaseRunView>,
}

pub fn run_view(run: &ReleaseRun) -> ReleaseRunView {
    let first_open = run
        .steps
        .iter()
        .find(|step| step.status != StepStatus::Done)
        .map(|step| step.id);
    let steps = STEP_IDS
        .into_iter()
        .map(|id| {
            let step = run.steps.iter().find(|entry| entry.id == id);
            let status = match step.map_or(StepStatus::Todo, |step| step.status) {
                StepStatus::Done => StepShown::Done,
                StepStatus::Failed => StepShown::Failed,
                StepStatus::Todo if run.state == RunState::Running && first_open == Some(id) => {
                    StepShown::Doing
                }
                StepStatus::Todo => StepShown::Todo,
            };
            RunStepView {
                id,
                label: step_label(id, &run.version, &run.sha),
                status,
                link: step.and_then(|step| step.link.clone()),
            }
        })
        .collect();
    ReleaseRunView {
        id: run.id,
        version: run.version.clone(),
        state: run.state,
        steps,
        question: question_of(run).map(|question| QuestionView {
            text: question.text,
            options: question.options,
        }),
    }
}

/// The release control of the Product; `None` until the repository was read.
pub async fn release_panel(
    conn: &mut PgConnection,
    at: ProductAt,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<ReleasePanel>> {
    let Some(ready) = ready_to_release(conn, at, now).await? else {
        return Ok(None);
    };
    let open = open_run(&mut *conn, at.product).await?;
    Ok(Some(ReleasePanel {
        proposal: ready.proposal,
        refusal: ready.refusal,
        sha: ready.sha,
        since: ready.since,
        changes: ready.tickets.len(),
        run: open.as_ref().map(run_view),
    }))
}

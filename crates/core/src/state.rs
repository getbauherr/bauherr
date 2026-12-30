//! What the event log of one Ticket folds to.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::events::{Closed, EventType, Stage, StallReason, Suggestion};
use crate::lifecycle::CardKind;
use crate::limits::read::words;

/// The open question of a Ticket; `card` is always `question`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "QuestionCard")]
pub struct Card {
    pub card: CardKind,
    pub reason: String,
    pub options: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub suggestion: Option<Suggestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub patch_id: String,
    pub head_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveRun {
    pub stage: Stage,
    pub run_id: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Reporter {
    pub rounds: i64,
    pub waiting: bool,
    pub reminded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    pub id: String,
    pub pr: i64,
    pub head_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub patch_id: String,
    pub base: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlreadyDone {
    pub by: String,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployStalled {
    pub reason: StallReason,
    pub checks: Vec<String>,
}

words! {
    pub enum BriefState {
        None = "none",
        Submitted = "submitted",
        Approved = "approved",
    }
}

words! {
    pub enum Checks {
        None = "none",
        Pending = "pending",
        Passed = "passed",
        Failed = "failed",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub stage: Stage,
    pub closed: Option<Closed>,
    pub card: Option<Card>,
    pub run: Option<LiveRun>,
    pub reporter: Reporter,
    pub verify_rounds: i64,
    pub extra_rounds: i64,
    pub failed_runs: i64,
    pub merge_refused: bool,
    pub brief: BriefState,
    pub returned: bool,
    pub rewriting: bool,
    pub failure: Option<String>,
    pub asked: Vec<String>,
    pub adopted: bool,
    pub waiting_author: bool,
    pub patch: Option<Patch>,
    pub reviewed: Option<String>,
    pub conflict: Option<Conflict>,
    pub already_done: Option<AlreadyDone>,
    pub checks: Checks,
    pub verdict: Option<Verdict>,
    pub overridden: bool,
    pub merged: bool,
    pub sent_back_after_merge: bool,
    pub merge_sha: Option<String>,
    pub deployed: bool,
    pub deploy_stalled: Option<DeployStalled>,
    pub accepted: bool,
    pub note: Option<String>,
    pub blocked_reason: Option<String>,
    pub last: Option<EventType>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            stage: Stage::Intake,
            closed: None,
            card: None,
            run: None,
            reporter: Reporter::default(),
            verify_rounds: 0,
            extra_rounds: 0,
            failed_runs: 0,
            merge_refused: false,
            brief: BriefState::None,
            returned: false,
            rewriting: false,
            failure: None,
            asked: Vec::new(),
            adopted: false,
            waiting_author: false,
            patch: None,
            reviewed: None,
            conflict: None,
            already_done: None,
            checks: Checks::None,
            verdict: None,
            overridden: false,
            merged: false,
            sent_back_after_merge: false,
            merge_sha: None,
            deployed: false,
            deploy_stalled: None,
            accepted: false,
            note: None,
            blocked_reason: None,
            last: None,
        }
    }
}

/// The two product settings the fold depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldOptions {
    pub required_checks: bool,
    pub deploy_checks: bool,
}

impl Default for FoldOptions {
    fn default() -> Self {
        Self {
            required_checks: true,
            deploy_checks: false,
        }
    }
}

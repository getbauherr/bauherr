//! What a Ticket makes of the state of its issue and pull request in the Mirror: the events to append.

use bauherr_core::events::{AppEvent, Closed, Stage, StallReason};
use bauherr_core::intake::ItemState;
use bauherr_core::lifecycle::deploy::deploy_overdue;
use bauherr_core::limits::is_js_space;
use bauherr_core::record::schema::TicketRecord;
use bauherr_core::state::{Checks, State};
use bauherr_core::text::disclosure::DISCLOSURE;
use chrono::{DateTime, Utc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactItem {
    pub state: ItemState,
    pub head_sha: Option<String>,
    pub merge_sha: Option<String>,
    pub base_ref: Option<String>,
    /// The head commit conflicts with its base.
    pub conflicts: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactComment {
    pub author: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactCheck {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
}

/// A check of the merge commit; `updated_at` is when the Mirror last saw it change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployCheck {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub updated_at: DateTime<Utc>,
}

/// A Ticket that waits for the checks `names` of its deployment since `since`, for at most `limit_minutes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployWait {
    pub names: Vec<String>,
    pub since: DateTime<Utc>,
    pub limit_minutes: i64,
    pub now: DateTime<Utc>,
    pub checks: Vec<DeployCheck>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReactInput {
    pub record: TicketRecord,
    pub state: State,
    /// When the last questions reached the forge.
    pub posted_at: Option<DateTime<Utc>>,
    pub issue: ReactItem,
    pub pull: Option<ReactItem>,
    pub comments: Vec<ReactComment>,
    /// The checks of the head commit of the patch.
    pub checks: Vec<ReactCheck>,
    pub required_names: Vec<String>,
    pub deploy: Option<DeployWait>,
    /// The factory closed the issue after the Ticket was last closed.
    pub close_written: bool,
}

const PASSING: [&str; 3] = ["success", "neutral", "skipped"];

fn passes(conclusion: Option<&str>) -> bool {
    conclusion.is_some_and(|conclusion| PASSING.contains(&conclusion))
}

fn is_factory(comment: &ReactComment) -> bool {
    comment
        .body
        .trim_start_matches(is_js_space)
        .starts_with(DISCLOSURE)
}

pub fn reporter_replied(input: &ReactInput) -> Vec<AppEvent> {
    let Some(posted_at) = input.posted_at.filter(|_| input.state.reporter.waiting) else {
        return Vec::new();
    };
    let replied = input.comments.iter().any(|comment| {
        comment.author == input.record.source.reporter
            && !is_factory(comment)
            && comment.created_at > posted_at
    });
    if replied {
        vec![AppEvent::ReporterReplied {}]
    } else {
        Vec::new()
    }
}

fn reported<'a>(checks: &'a [ReactCheck], name: &'a str) -> impl Iterator<Item = &'a ReactCheck> {
    checks.iter().filter(move |check| check.name == name)
}

fn required_state(checks: &[ReactCheck], names: &[String]) -> Checks {
    let failed =
        |check: &ReactCheck| check.status == "completed" && !passes(check.conclusion.as_deref());
    if names.iter().any(|name| reported(checks, name).any(failed)) {
        return Checks::Failed;
    }
    let settled = names.iter().all(|name| {
        reported(checks, name).next().is_some()
            && reported(checks, name).all(|check| check.status == "completed")
    });
    if settled {
        Checks::Passed
    } else {
        Checks::Pending
    }
}

/// How the checks of a commit stand. With required names only those count, and each must have reported;
/// without, every check counts and at least one must exist. Never `Checks::None`.
pub fn checks_state(checks: &[ReactCheck], required_names: &[String]) -> Checks {
    if !required_names.is_empty() {
        return required_state(checks, required_names);
    }
    if checks.is_empty() || checks.iter().any(|check| check.status != "completed") {
        Checks::Pending
    } else if checks
        .iter()
        .all(|check| passes(check.conclusion.as_deref()))
    {
        Checks::Passed
    } else {
        Checks::Failed
    }
}

pub fn checks_finished(input: &ReactInput) -> Vec<AppEvent> {
    let (Some(patch), Some(pull)) = (&input.state.patch, &input.pull) else {
        return Vec::new();
    };
    if input.state.checks != Checks::Pending || pull.head_sha.as_ref() != Some(&patch.head_sha) {
        return Vec::new();
    }
    match checks_state(&input.checks, &input.required_names) {
        Checks::Pending | Checks::None => Vec::new(),
        outcome => vec![AppEvent::ChecksFinished {
            patch_id: patch.id.clone(),
            passed: outcome == Checks::Passed,
        }],
    }
}

fn open(pull: Option<&ReactItem>) -> Option<&ReactItem> {
    pull.filter(|pull| pull.state == ItemState::Open)
}

fn conflict_base(input: &ReactInput) -> Option<&str> {
    let pull = open(input.pull.as_ref()).filter(|pull| pull.conflicts)?;
    let head = input.state.patch.as_ref().map(|patch| &patch.head_sha);
    if input.state.adopted && pull.head_sha.as_ref() != head {
        None
    } else {
        pull.base_ref.as_deref()
    }
}

pub fn pull_conflicted(input: &ReactInput) -> Vec<AppEvent> {
    let state = &input.state;
    let (Some(patch), Some(base)) = (&state.patch, conflict_base(input)) else {
        return Vec::new();
    };
    let known = state
        .conflict
        .as_ref()
        .is_some_and(|conflict| conflict.patch_id == patch.id);
    if state.merged || !matches!(state.stage, Stage::Verify | Stage::Ship) || known {
        return Vec::new();
    }
    vec![AppEvent::PullConflicted {
        patch_id: patch.id.clone(),
        base: base.to_owned(),
    }]
}

pub fn pull_merged(input: &ReactInput) -> Vec<AppEvent> {
    let state = &input.state;
    let at_merge_stage =
        state.stage == Stage::Ship || (state.adopted && state.stage == Stage::Verify);
    if !at_merge_stage || state.merged {
        return Vec::new();
    }
    let merged = input
        .pull
        .as_ref()
        .filter(|pull| pull.state == ItemState::Merged);
    match merged.and_then(|pull| pull.merge_sha.clone()) {
        Some(sha) => vec![AppEvent::ShipMerged { sha }],
        None => Vec::new(),
    }
}

fn pull_is(input: &ReactInput, state: ItemState) -> bool {
    input.pull.as_ref().is_some_and(|pull| pull.state == state)
}

fn closed_on_forge() -> Vec<AppEvent> {
    vec![AppEvent::TicketClosed {
        reason: Closed::ClosedOnForge,
        note: None,
    }]
}

pub fn issue_closed(input: &ReactInput) -> Vec<AppEvent> {
    let state = &input.state;
    let settled = state.closed.is_some()
        || state.merged
        || state.sent_back_after_merge
        || (state.adopted && pull_is(input, ItemState::Merged))
        || matches!(state.stage, Stage::Ship | Stage::Done);
    if settled || input.issue.state != ItemState::Closed {
        Vec::new()
    } else {
        closed_on_forge()
    }
}

pub fn pull_closed(input: &ReactInput) -> Vec<AppEvent> {
    if input.state.adopted && pull_is(input, ItemState::Closed) {
        closed_on_forge()
    } else {
        Vec::new()
    }
}

fn reopenable(input: &ReactInput) -> bool {
    match input.state.closed {
        Some(Closed::Archived) => input.close_written,
        Some(Closed::ClosedOnForge) => !(input.state.adopted && pull_is(input, ItemState::Closed)),
        _ => false,
    }
}

pub fn issue_reopened(input: &ReactInput) -> Vec<AppEvent> {
    if reopenable(input) && input.issue.state == ItemState::Open {
        vec![AppEvent::TicketRestored {}]
    } else {
        Vec::new()
    }
}

pub fn head_moved(input: &ReactInput) -> Vec<AppEvent> {
    let (Some(patch), Some(pull)) = (&input.state.patch, open(input.pull.as_ref())) else {
        return Vec::new();
    };
    match &pull.head_sha {
        Some(head_sha) if input.state.adopted && *head_sha != patch.head_sha => {
            vec![AppEvent::PullAdopted {
                pr: patch.pr,
                head_sha: head_sha.clone(),
                patch_id: format!("adopted:{head_sha}"),
            }]
        }
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeployResult {
    Success,
    Failure,
    None,
}

fn deploy_result(wait: &DeployWait, name: &str) -> DeployResult {
    let Some(check) = wait
        .checks
        .iter()
        .find(|check| check.name == name)
        .filter(|check| check.status == "completed")
    else {
        return DeployResult::None;
    };
    if passes(check.conclusion.as_deref()) {
        DeployResult::Success
    } else if check.updated_at > wait.since {
        DeployResult::Failure
    } else {
        DeployResult::None
    }
}

pub fn deploy_finished(input: &ReactInput) -> Vec<AppEvent> {
    let Some(deploy) = &input.deploy else {
        return Vec::new();
    };
    let names_of = |result: DeployResult| -> Vec<String> {
        deploy
            .names
            .iter()
            .filter(|name| deploy_result(deploy, name) == result)
            .cloned()
            .collect()
    };
    let failed = names_of(DeployResult::Failure);
    if !failed.is_empty() {
        return vec![AppEvent::ShipDeployStalled {
            reason: StallReason::Failed,
            checks: failed,
        }];
    }
    if names_of(DeployResult::Success).len() == deploy.names.len() {
        return vec![AppEvent::ShipDeployed {}];
    }
    if !deploy_overdue(deploy.since, deploy.now, deploy.limit_minutes) {
        return Vec::new();
    }
    vec![AppEvent::ShipDeployStalled {
        reason: StallReason::Overdue,
        checks: names_of(DeployResult::None),
    }]
}

/// The events the Ticket appends. A Ticket closed on the forge or archived can only be restored; a close
/// seen on the forge is the only event of its turn; otherwise every reaction that applies, in a fixed order.
pub fn react(input: &ReactInput) -> Vec<AppEvent> {
    if matches!(
        input.state.closed,
        Some(Closed::Archived | Closed::ClosedOnForge)
    ) {
        return issue_reopened(input);
    }
    if let Some(closed) = pull_closed(input)
        .into_iter()
        .chain(issue_closed(input))
        .next()
    {
        return vec![closed];
    }
    [
        reporter_replied,
        checks_finished,
        pull_conflicted,
        pull_merged,
        head_moved,
        deploy_finished,
    ]
    .iter()
    .flat_map(|reaction| reaction(input))
    .collect()
}

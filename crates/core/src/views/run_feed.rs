//! The feed of a ticket's stages: runs with their steps, steers and the events that matter, in time order.

use serde::Serialize;
use ts_rs::TS;

use crate::events::{CommentRole, EventType, Stage};
use crate::lifecycle::Role;
use crate::runs::schema::RunStatus;
use crate::runs::steps::{StepKind, StepStatus, StoredStep, kind_of};

use super::activity::{EventView, LoggedEvent};
use super::iso::iso;
use super::timeline::TimelineKind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SteerRef {
    pub author: String,
    pub read_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedStep {
    pub kind: StepKind,
    pub at: String,
    pub text: String,
    pub plan_step: Option<i64>,
    pub output: Option<String>,
    pub status: StepStatus,
    pub files: Vec<String>,
    pub steer: Option<SteerRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedRun {
    pub id: i64,
    pub stage: Stage,
    pub role: Role,
    pub status: RunStatus,
    pub round: usize,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub beat_at: String,
    pub error: Option<String>,
    pub steps: Vec<FeedStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct FeedEvent {
    pub id: i64,
    pub stage: Stage,
    pub at: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "type", rename_all = "lowercase")]
#[ts(export)]
pub enum FeedItem {
    Run(FeedRun),
    Event(FeedEvent),
}

impl FeedItem {
    pub const fn stage(&self) -> Stage {
        match self {
            Self::Run(run) => run.stage,
            Self::Event(event) => event.stage,
        }
    }

    fn key(&self) -> &str {
        match self {
            Self::Run(run) => run.started_at.as_deref().unwrap_or(&run.beat_at),
            Self::Event(event) => &event.at,
        }
    }
}

/// An owner's comment to a running agent and when the agent got it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SteerView {
    pub id: i64,
    pub at: String,
    pub author: String,
    pub role: CommentRole,
    pub text: String,
    pub read_at: Option<String>,
}

/// A request comment: the part of it the steering view needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRef {
    pub id: i64,
    pub at: String,
    pub author: String,
    pub role: CommentRole,
    pub text: String,
}

/// Comments with the time the first delivery that reached them was made.
pub fn steering_of(comments: &[CommentRef], events: &[LoggedEvent]) -> Vec<SteerView> {
    comments
        .iter()
        .map(|comment| SteerView {
            id: comment.id,
            at: comment.at.clone(),
            author: comment.author.clone(),
            role: comment.role,
            text: comment.text.clone(),
            read_at: events.iter().find_map(|logged| match &logged.event {
                crate::events::AppEvent::RunCommentsDelivered { through, .. }
                    if *through >= comment.id =>
                {
                    Some(iso(&logged.created_at))
                }
                _ => None,
            }),
        })
        .collect()
}

/// A run as the feed needs it; times are the ISO strings of the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedRunInput {
    pub id: i64,
    pub stage: Stage,
    pub role: Role,
    pub status: RunStatus,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub beat_at: String,
    pub error: Option<String>,
    pub steps: Vec<StoredStep>,
}

fn step_of(step: &StoredStep, last: bool, claimed: bool) -> FeedStep {
    let status = step.status.unwrap_or(if last && claimed {
        StepStatus::Running
    } else {
        StepStatus::Done
    });
    FeedStep {
        kind: kind_of(step),
        at: step.at.clone(),
        text: step.text.clone(),
        plan_step: step.plan_step,
        output: step.output.clone(),
        status,
        files: step.files.clone().unwrap_or_default(),
        steer: None,
    }
}

fn steer_step(steer: &SteerView) -> FeedStep {
    FeedStep {
        kind: StepKind::Steer,
        at: steer.at.clone(),
        text: steer.text.clone(),
        plan_step: None,
        output: None,
        status: StepStatus::Done,
        files: Vec::new(),
        steer: Some(SteerRef {
            author: steer.author.clone(),
            read_at: steer.read_at.clone(),
        }),
    }
}

fn within(at: &str, run: &FeedRunInput) -> bool {
    run.started_at.as_deref().is_some_and(|started| {
        at >= started
            && run
                .finished_at
                .as_deref()
                .is_none_or(|finished| at <= finished)
    })
}

fn steps_of(run: &FeedRunInput, steering: &[SteerView]) -> Vec<FeedStep> {
    let claimed = run.status == RunStatus::Claimed;
    let count = run.steps.len();
    let mut steps: Vec<FeedStep> = run
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| step_of(step, index + 1 == count, claimed))
        .collect();
    steps.extend(
        steering
            .iter()
            .filter(|steer| within(&steer.at, run))
            .map(steer_step),
    );
    steps.sort_by(|a, b| a.at.cmp(&b.at));
    steps
}

fn is_shown(event: &EventView) -> bool {
    let noise = matches!(
        event.kind,
        EventType::RequestCommented | EventType::RunCommentsDelivered
    ) || event.kind.as_str().starts_with("forge.write.");
    let weighty = matches!(
        event.mark_kind,
        TimelineKind::Owner | TimelineKind::Factory | TimelineKind::Criteria
    ) || event.enters.is_some();
    !noise && weighty
}

/// The events worth a line in the feed, each in the stage the ticket was in when it happened.
pub fn events_of_stages(events: &[EventView]) -> Vec<FeedEvent> {
    let mut stage = Stage::Intake;
    let mut feed = Vec::new();
    for event in events {
        let at = stage;
        if let Some(enters) = event.enters {
            stage = enters;
        }
        if is_shown(event) {
            feed.push(FeedEvent {
                id: event.id,
                stage: at,
                at: event.at.clone(),
                text: event.label.clone(),
            });
        }
    }
    feed
}

pub fn run_feed(
    runs: &[FeedRunInput],
    events: &[EventView],
    steering: &[SteerView],
) -> Vec<FeedItem> {
    let mut feed: Vec<FeedItem> = runs
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let round = runs[..=index]
                .iter()
                .filter(|other| other.stage == run.stage && other.role == run.role)
                .count();
            FeedItem::Run(FeedRun {
                id: run.id,
                stage: run.stage,
                role: run.role,
                status: run.status,
                round,
                started_at: run.started_at.clone(),
                ended_at: run.finished_at.clone(),
                beat_at: run.beat_at.clone(),
                error: run.error.clone(),
                steps: steps_of(run, steering),
            })
        })
        .collect();
    feed.extend(events_of_stages(events).into_iter().map(FeedItem::Event));
    feed.sort_by(|a, b| a.key().cmp(b.key()));
    feed
}

pub fn feed_of_stage(feed: &[FeedItem], stage: Stage) -> Vec<&FeedItem> {
    feed.iter().filter(|item| item.stage() == stage).collect()
}

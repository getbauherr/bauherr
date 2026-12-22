//! The mark an event leaves on the Timeline: who acted, how it went, which stage it enters.

use serde::Serialize;
use ts_rs::TS;

use crate::events::{AppEvent, ApprovedBy, Closed, Stage};
use crate::limits::read::words;

use super::stages::stage_entry;
use super::ts::ts_words;

words! {
    pub enum TimelineKind {
        Run = "run",
        Owner = "owner",
        Factory = "factory",
        Criteria = "criteria",
        Other = "other",
    }
}

words! {
    pub enum TimelineTone {
        Neutral = "neutral",
        Ok = "ok",
        Warn = "warn",
        Error = "error",
    }
}

ts_words!(TimelineKind, TimelineTone);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TimelineMark {
    pub kind: TimelineKind,
    pub tone: TimelineTone,
    pub state: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeline {
    pub mark: TimelineMark,
    pub enters: Option<Stage>,
}

const fn mark(kind: TimelineKind, state: Option<&'static str>, tone: TimelineTone) -> TimelineMark {
    TimelineMark { kind, tone, state }
}

const fn run(state: &'static str, tone: TimelineTone) -> TimelineMark {
    mark(TimelineKind::Run, Some(state), tone)
}

const fn owner(state: Option<&'static str>, tone: TimelineTone) -> TimelineMark {
    mark(TimelineKind::Owner, state, tone)
}

const fn factory(state: &'static str, tone: TimelineTone) -> TimelineMark {
    mark(TimelineKind::Factory, Some(state), tone)
}

const fn other(state: Option<&'static str>, tone: TimelineTone) -> TimelineMark {
    mark(TimelineKind::Other, state, tone)
}

fn tone_of(ok: bool) -> TimelineTone {
    if ok {
        TimelineTone::Ok
    } else {
        TimelineTone::Error
    }
}

#[allow(clippy::too_many_lines, clippy::match_same_arms)]
fn mark_of(event: &AppEvent) -> TimelineMark {
    use TimelineTone::{Error, Neutral, Ok, Warn};
    match event {
        AppEvent::IntakeAccepted {} => factory("Accepted", Ok),
        AppEvent::IntakeAsked { .. } => factory("Asked the reporter", Neutral),
        AppEvent::ReporterReplied {} | AppEvent::ReporterReminded {} => other(None, Neutral),
        AppEvent::ReporterSilent {} => other(Some("Silent"), Warn),
        AppEvent::IntakeClosed { .. } => factory("Closed", Neutral),
        AppEvent::IntakeDisputed {} => factory("Disputed", Warn),
        AppEvent::RunStarted { .. } => run("Queued", Neutral),
        AppEvent::RunFailed { .. } => run("Failed", Error),
        AppEvent::RunReleased { .. } => run("Released", Neutral),
        AppEvent::RunExpired { .. } => run("Expired", Error),
        AppEvent::BriefSubmitted { .. } | AppEvent::BuildSubmitted { .. } => run("Submitted", Ok),
        AppEvent::BriefApproved {
            by: ApprovedBy::Owner,
        } => owner(Some("Approved"), Ok),
        AppEvent::BriefApproved {
            by: ApprovedBy::Rule,
        } => factory("By rule", Ok),
        AppEvent::BriefChangesRequested { .. } => owner(Some("Changes asked"), Warn),
        AppEvent::BriefDiscarded {} => owner(Some("Discarded"), Neutral),
        AppEvent::BriefRefined { .. } => factory("Refined the Brief", Neutral),
        AppEvent::BriefRefineFailed { .. } => factory("Could not refine", Warn),
        AppEvent::BuildAlreadyDone { .. } => run("Already done", Ok),
        AppEvent::TicketDoneElsewhere {} => owner(Some("Closed"), Neutral),
        AppEvent::PullAdopted { .. } | AppEvent::PullUpdated { .. } => other(None, Neutral),
        AppEvent::PullConflicted { .. } => other(Some("Conflict"), Warn),
        AppEvent::ChecksFinished { passed, .. } => {
            run(if *passed { "Passed" } else { "Failed" }, tone_of(*passed))
        }
        AppEvent::ReviewSubmitted { findings: 0, .. } => run("Clean", Ok),
        AppEvent::ReviewSubmitted { .. } => run("Findings", Warn),
        AppEvent::VerifyPassed { .. } => run("Passed", Ok),
        AppEvent::VerifyChanges { .. } => run("Changes asked", Warn),
        AppEvent::ShipMerged { .. } => other(Some("Merged"), Ok),
        AppEvent::ShipDeployed {} => other(Some("Deployed"), Ok),
        AppEvent::ShipDeployStalled { .. } => other(Some("Stalled"), Error),
        AppEvent::ResultAccepted { auto: Some(_) } => factory("Accepted by the factory", Ok),
        AppEvent::ResultAccepted { auto: None } => owner(Some("Accepted"), Ok),
        AppEvent::ResultSentBack { .. } => owner(Some("Sent back"), Warn),
        AppEvent::ProductionApproved {} => owner(Some("Approved"), Ok),
        AppEvent::ProductionHeld {} => owner(Some("Held"), Warn),
        AppEvent::OwnerNote { .. } => owner(None, Neutral),
        AppEvent::RequestCommented { .. }
        | AppEvent::ForgeWriteStarted { .. }
        | AppEvent::ForgeWriteDone { .. } => other(None, Neutral),
        AppEvent::RunCommentsDelivered { .. } => run("Delivered", Neutral),
        AppEvent::TicketClosed { reason, .. } => {
            let kind = if *reason == Closed::ClosedOnForge {
                TimelineKind::Other
            } else {
                TimelineKind::Owner
            };
            mark(kind, Some("Closed"), Neutral)
        }
        AppEvent::TicketRestored {} => owner(Some("Restored"), Neutral),
        AppEvent::TicketBlocked { reason: None } => factory("Unblocked", Ok),
        AppEvent::TicketBlocked { reason: Some(_) } => factory("Blocked", Warn),
        AppEvent::CriteriaDropped { .. } => mark(TimelineKind::Criteria, Some("Dropped"), Warn),
        AppEvent::VerifyOverridden { .. } => owner(Some("Overridden"), Warn),
        AppEvent::QuestionAsked { .. } => factory("Asked you", Warn),
        AppEvent::QuestionAnswered { .. } => owner(Some("Answered"), Neutral),
        AppEvent::ForgeWriteFailed { .. } => other(Some("Failed"), Error),
        AppEvent::ForgeWriteDeferred { .. } => other(Some("Drafted"), Neutral),
    }
}

pub fn timeline_of(event: &AppEvent) -> Timeline {
    Timeline {
        mark: mark_of(event),
        enters: stage_entry(event.kind()),
    }
}

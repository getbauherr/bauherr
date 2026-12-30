//! What a board card shows besides its status: progress, silence, detail text and where it moved back from.

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::events::{EventType, Stage};
use crate::state::Card;

use super::iso::iso;
use super::stages::{AGENT_SILENCE_MS, MINUTE_MS, stage_entry};
use super::status::WaitingOn;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Progress {
    pub step: i64,
    pub of: i64,
}

/// A stage-moving event of a ticket and when it happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageMove {
    pub kind: EventType,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackMove {
    pub from: Stage,
    pub at: DateTime<Utc>,
    pub now: Stage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct BackFrom {
    pub stage: Stage,
    pub at: String,
}

pub fn progress_of(plan_step: Option<i64>, plan_steps: i64) -> Option<Progress> {
    match plan_step {
        Some(step) if plan_steps != 0 => Some(Progress {
            step: step.min(plan_steps),
            of: plan_steps,
        }),
        _ => None,
    }
}

pub fn silent_minutes_of(silent_ms: Option<i64>) -> Option<i64> {
    silent_ms
        .filter(|ms| *ms >= AGENT_SILENCE_MS)
        .map(|ms| ms.div_euclid(MINUTE_MS))
}

fn target_of(kind: EventType, adopted: bool, approved: bool) -> Option<Stage> {
    match kind {
        EventType::BriefApproved | EventType::ResultSentBack => {
            Some(if adopted { Stage::Verify } else { Stage::Build })
        }
        EventType::VerifyChanges => (!adopted).then_some(Stage::Build),
        EventType::BriefChangesRequested => approved.then_some(Stage::Brief),
        other => stage_entry(other),
    }
}

/// Where a ticket went back from, if its last move was backwards, and the stage it sits in now.
pub fn back_move_of(moves: &[StageMove], adopted: bool) -> Option<BackMove> {
    let mut at = Stage::Intake;
    let mut approved = false;
    let mut back: Option<(Stage, DateTime<Utc>)> = None;
    for event in moves {
        let target = target_of(event.kind, adopted, approved);
        match event.kind {
            EventType::BriefApproved => approved = true,
            EventType::BriefSubmitted | EventType::BriefChangesRequested => approved = false,
            _ => {}
        }
        let Some(target) = target.filter(|target| *target != at) else {
            continue;
        };
        back = (target < at).then_some((at, event.at));
        at = target;
    }
    back.map(|(from, when)| BackMove {
        from,
        at: when,
        now: at,
    })
}

/// The back-move of a row, only while the ticket still sits where the move led.
pub fn back_from_of(moves: &[StageMove], adopted: bool, stage: Stage) -> Option<BackFrom> {
    back_move_of(moves, adopted)
        .filter(|back| back.now == stage)
        .map(|back| BackFrom {
            stage: back.from,
            at: iso(&back.at),
        })
}

pub struct DetailInput<'a> {
    pub card: Option<&'a Card>,
    pub stage: Stage,
    pub waiting_on: WaitingOn,
    pub run_step: Option<&'a str>,
    pub reporter_round: Option<i64>,
    pub verify_rounds: i64,
}

/// The line under a board card's title: why it is parked, what the run does, or which round it is in.
pub fn detail_of(input: &DetailInput) -> Option<String> {
    if let Some(card) = input.card.filter(|card| card.reason == "parked") {
        let text = card.text.as_deref().unwrap_or_default();
        return Some(format!("Parked: {text} ({})", input.stage));
    }
    if let Some(step) = input.run_step.filter(|step| !step.is_empty()) {
        return Some(step.to_owned());
    }
    if input.waiting_on == WaitingOn::Reporter
        && let Some(round) = input.reporter_round
    {
        return Some(format!("Question round {round}"));
    }
    if input.verify_rounds > 0 && matches!(input.stage, Stage::Build | Stage::Verify) {
        return Some(format!("Round {}", input.verify_rounds + 1));
    }
    None
}

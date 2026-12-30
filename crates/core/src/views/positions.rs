//! The two positions of a verify-rounds question: what the verifier found and what the builder handed over.

use serde::Serialize;
use ts_rs::TS;

use crate::events::{EventType, Stage};
use crate::lifecycle::CardKind;
use crate::limits::{is_js_space, utf16_len, utf16_prefix};
use crate::record::schema::{FindingStatus, TicketRecord};
use crate::runs::schema::RunStatus;
use crate::state::Card;

pub const FINDING_CAP: usize = 300;
pub const HANDOFF_CAP: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Position {
    pub text: String,
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Positions {
    pub rounds: usize,
    pub verifier: Option<Position>,
    pub builder: Option<Position>,
    pub handoff_run_id: Option<i64>,
}

/// A run of the ticket: the part of it positions need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunRef {
    pub id: i64,
    pub stage: Stage,
    pub status: RunStatus,
}

fn capped(text: &str, cap: usize) -> Position {
    if utf16_len(text) > cap {
        let head = utf16_prefix(text, cap - 1).trim_end_matches(is_js_space);
        Position {
            text: format!("{head}…"),
            cut: true,
        }
    } else {
        Position {
            text: text.to_owned(),
            cut: false,
        }
    }
}

/// Only the verify-rounds question has positions; `events` are the ticket's event types in log order.
pub fn positions_of(
    card: Option<&Card>,
    record: &TicketRecord,
    runs: &[RunRef],
    events: &[EventType],
) -> Option<Positions> {
    card.filter(|card| card.card == CardKind::Question && card.reason == "verify-rounds")?;
    let finding = record
        .findings
        .iter()
        .rfind(|finding| matches!(finding.status, FindingStatus::Open | FindingStatus::Fixing));
    let handoff_run = runs.iter().rfind(|run| {
        run.stage == Stage::Build && matches!(run.status, RunStatus::Submitted | RunStatus::Failed)
    });
    Some(Positions {
        rounds: events
            .iter()
            .filter(|event| **event == EventType::VerifyChanges)
            .count(),
        verifier: finding.map(|finding| capped(&finding.text, FINDING_CAP)),
        builder: (!record.handoff.is_empty()).then(|| capped(&record.handoff, HANDOFF_CAP)),
        handoff_run_id: handoff_run.map(|run| run.id),
    })
}

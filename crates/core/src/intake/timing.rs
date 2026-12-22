use chrono::{DateTime, Utc};

use super::{DAY_MS, StoredEvent};
use crate::events::{AppEvent, EventType, WriteKind};
use crate::state::State;

pub const REMINDER: &str = "We are still waiting for your answer to the questions above. Reply here when you can; the ticket stays open until then.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReporterTiming {
    pub remind_days: i64,
    pub silent_days: i64,
}

impl Default for ReporterTiming {
    fn default() -> Self {
        Self {
            remind_days: 7,
            silent_days: 21,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    Remind,
    Silent,
}

/// When the last questions reached the forge: the first question write after the last `intake.asked`.
pub fn question_posted_at(events: &[StoredEvent]) -> Option<DateTime<Utc>> {
    let asked = events
        .iter()
        .rposition(|stored| stored.event.kind() == EventType::IntakeAsked)?;
    events[asked + 1..].iter().find_map(|stored| {
        matches!(
            stored.event,
            AppEvent::ForgeWriteDone {
                kind: WriteKind::Question,
                ..
            }
        )
        .then_some(stored.created_at)
    })
}

/// Whether the reporter is due a reminder or the Ticket moves on without the answer. Silence wins when both are due.
pub fn reporter_due(
    state: &State,
    posted_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    timing: ReporterTiming,
) -> Option<Due> {
    let posted_at = posted_at.filter(|_| state.reporter.waiting)?;
    let elapsed = (now - posted_at).num_milliseconds();
    if elapsed >= timing.silent_days.saturating_mul(DAY_MS) {
        Some(Due::Silent)
    } else if elapsed >= timing.remind_days.saturating_mul(DAY_MS) && !state.reporter.reminded {
        Some(Due::Remind)
    } else {
        None
    }
}

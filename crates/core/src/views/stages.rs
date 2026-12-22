//! Which events move a Ticket between stages and which end it.

use crate::events::{Closed, EventType, Stage};
use crate::limits::read::words;

use super::ts::ts_words;

pub const DAY_MS: i64 = 86_400_000;
pub const MINUTE_MS: i64 = 60_000;
/// A claimed run silent for this long counts as stuck.
pub const AGENT_SILENCE_MS: i64 = 10 * MINUTE_MS;
/// A session seen within this window counts as working or idle, not silent.
pub const IDLE_WINDOW_MS: i64 = 2 * MINUTE_MS;

pub const TERMINAL_EVENTS: [EventType; 6] = [
    EventType::ResultAccepted,
    EventType::ProductionApproved,
    EventType::TicketClosed,
    EventType::TicketDoneElsewhere,
    EventType::IntakeClosed,
    EventType::BriefDiscarded,
];

/// Terminal events that mean the work was done.
pub const ACCEPTED_EVENTS: [EventType; 3] = [
    EventType::ResultAccepted,
    EventType::ProductionApproved,
    EventType::TicketDoneElsewhere,
];

/// Events that count a ticket as done in the time and cost figures.
pub const ACCEPTING_EVENTS: [EventType; 2] =
    [EventType::ResultAccepted, EventType::TicketDoneElsewhere];

pub const STAGE_ENTRY_EVENTS: [EventType; 13] = [
    EventType::IntakeAccepted,
    EventType::BriefApproved,
    EventType::BuildSubmitted,
    EventType::VerifyPassed,
    EventType::VerifyOverridden,
    EventType::VerifyChanges,
    EventType::ResultSentBack,
    EventType::ResultAccepted,
    EventType::ProductionApproved,
    EventType::TicketClosed,
    EventType::TicketDoneElsewhere,
    EventType::IntakeClosed,
    EventType::BriefDiscarded,
];

/// Events a card's back-move is read from: the stage entries plus the two Brief moves.
pub const MOVE_TYPES: [EventType; 15] = [
    EventType::IntakeAccepted,
    EventType::BriefApproved,
    EventType::BuildSubmitted,
    EventType::VerifyPassed,
    EventType::VerifyOverridden,
    EventType::VerifyChanges,
    EventType::ResultSentBack,
    EventType::ResultAccepted,
    EventType::ProductionApproved,
    EventType::TicketClosed,
    EventType::TicketDoneElsewhere,
    EventType::IntakeClosed,
    EventType::BriefDiscarded,
    EventType::BriefSubmitted,
    EventType::BriefChangesRequested,
];

/// The stage an event moves the ticket into, if it moves it.
pub const fn stage_entry(event: EventType) -> Option<Stage> {
    match event {
        EventType::IntakeAccepted => Some(Stage::Brief),
        EventType::BriefApproved | EventType::VerifyChanges | EventType::ResultSentBack => {
            Some(Stage::Build)
        }
        EventType::BuildSubmitted => Some(Stage::Verify),
        EventType::VerifyPassed | EventType::VerifyOverridden => Some(Stage::Ship),
        EventType::ResultAccepted
        | EventType::ProductionApproved
        | EventType::TicketClosed
        | EventType::TicketDoneElsewhere
        | EventType::IntakeClosed
        | EventType::BriefDiscarded => Some(Stage::Done),
        _ => None,
    }
}

words! {
    /// How an ended ticket ended.
    pub enum Ended {
        Accepted = "accepted",
        Closed = "closed",
    }
}

ts_words!(Ended, Closed);

/// How the last terminal event ended the ticket; an ended ticket without one reads as closed.
pub fn ended_of(terminal: Option<EventType>) -> Option<Ended> {
    terminal.map(|event| {
        if ACCEPTED_EVENTS.contains(&event) {
            Ended::Accepted
        } else {
            Ended::Closed
        }
    })
}

/// Why a closed ticket was closed: a discarded Brief, or the reason of the closing event.
pub fn closed_as_of(terminal: Option<EventType>, reason: Option<&str>) -> Option<Closed> {
    if terminal == Some(EventType::BriefDiscarded) {
        return Some(Closed::Discarded);
    }
    reason.and_then(Closed::from_word)
}

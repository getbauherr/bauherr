use bauherr_core::events::{Closed, EventType, Stage};
use bauherr_core::views::stages::{
    Ended, MOVE_TYPES, STAGE_ENTRY_EVENTS, TERMINAL_EVENTS, closed_as_of, ended_of, stage_entry,
};

#[test]
fn thirteen_events_enter_a_stage() {
    let entering: Vec<(&str, &str)> = EventType::WORDS
        .iter()
        .filter_map(|(word, kind)| stage_entry(*kind).map(|stage| (*word, stage.as_str())))
        .collect();
    assert_eq!(
        entering,
        [
            ("intake.accepted", "brief"),
            ("intake.closed", "done"),
            ("brief.approved", "build"),
            ("brief.discarded", "done"),
            ("build.submitted", "verify"),
            ("ticket.done-elsewhere", "done"),
            ("verify.passed", "ship"),
            ("verify.changes", "build"),
            ("result.accepted", "done"),
            ("result.sent-back", "build"),
            ("production.approved", "done"),
            ("ticket.closed", "done"),
            ("verify.overridden", "ship"),
        ]
    );
    assert!(
        STAGE_ENTRY_EVENTS
            .iter()
            .all(|kind| stage_entry(*kind).is_some())
    );
    assert_eq!(STAGE_ENTRY_EVENTS.len(), 13);
}

#[test]
fn moves_are_the_stage_entries_and_the_two_brief_moves() {
    assert_eq!(MOVE_TYPES[..13], STAGE_ENTRY_EVENTS);
    assert_eq!(
        MOVE_TYPES[13..],
        [EventType::BriefSubmitted, EventType::BriefChangesRequested]
    );
}

#[test]
fn six_events_end_a_ticket_and_all_of_them_enter_done() {
    assert_eq!(
        TERMINAL_EVENTS.map(EventType::as_str),
        [
            "result.accepted",
            "production.approved",
            "ticket.closed",
            "ticket.done-elsewhere",
            "intake.closed",
            "brief.discarded",
        ]
    );
    assert!(
        TERMINAL_EVENTS
            .iter()
            .all(|kind| stage_entry(*kind) == Some(Stage::Done))
    );
}

#[test]
fn accepted_work_ends_accepted_and_the_rest_closed() {
    assert_eq!(ended_of(None), None);
    assert_eq!(
        ended_of(Some(EventType::ResultAccepted)),
        Some(Ended::Accepted)
    );
    assert_eq!(
        ended_of(Some(EventType::ProductionApproved)),
        Some(Ended::Accepted)
    );
    assert_eq!(
        ended_of(Some(EventType::TicketDoneElsewhere)),
        Some(Ended::Accepted)
    );
    assert_eq!(ended_of(Some(EventType::TicketClosed)), Some(Ended::Closed));
    assert_eq!(
        ended_of(Some(EventType::BriefDiscarded)),
        Some(Ended::Closed)
    );
}

#[test]
fn a_closed_ticket_says_why() {
    assert_eq!(
        closed_as_of(Some(EventType::BriefDiscarded), None),
        Some(Closed::Discarded)
    );
    assert_eq!(
        closed_as_of(Some(EventType::IntakeClosed), Some("not-a-bug")),
        Some(Closed::NotABug)
    );
    assert_eq!(
        closed_as_of(Some(EventType::TicketClosed), Some("archived")),
        Some(Closed::Archived)
    );
    assert_eq!(
        closed_as_of(Some(EventType::TicketClosed), Some("unknown")),
        None
    );
    assert_eq!(closed_as_of(Some(EventType::TicketClosed), None), None);
}

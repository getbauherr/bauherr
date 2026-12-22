use bauherr_core::events::{AppEvent, EventType, Stage};
use bauherr_core::lifecycle::CardKind;
use bauherr_core::state::Card;
use bauherr_core::views::labels::label_of;
use bauherr_core::views::stages::Ended;
use bauherr_core::views::status::{
    STUCK_REASONS, StatusInput, TicketState, TicketStatus, WaitingOn, is_stuck, state_of,
    state_of_card, status_of,
};
use bauherr_core::views::timeline::{TimelineKind, TimelineTone, timeline_of};
use serde_json::json;

use crate::support::{ev, every_event, plain};

fn card(kind: CardKind, reason: &str) -> Card {
    Card {
        card: kind,
        reason: reason.to_owned(),
        options: Vec::new(),
        text: None,
        suggestion: None,
    }
}

#[test]
fn every_event_type_has_a_plain_sentence() {
    let events = every_event();
    assert_eq!(events.len(), 48);
    for event in &events {
        let label = label_of(event);
        let kind = event.kind().as_str();
        assert!(
            label.starts_with(|c: char| c.is_ascii_uppercase())
                && (kind == "brief.refined" || !label.contains('.'))
                && !label.ends_with(char::is_whitespace),
            "{kind}: {label}"
        );
        assert!(!label.contains(kind), "{kind}: {label}");
    }
}

#[test]
fn the_label_table_reads_as_the_typescript_one() {
    let table: Vec<String> = every_event()
        .iter()
        .map(|event| format!("{}: {}", event.kind(), label_of(event)))
        .collect();
    insta::assert_snapshot!(table.join("\n"));
}

#[test]
fn labels_say_what_happened() {
    let label = |kind: &str, over| label_of(&ev(kind, over));
    assert_eq!(
        label("build.submitted", json!({})),
        "A patch was submitted as pull request #12"
    );
    assert_eq!(
        label("ticket.closed", json!({ "reason": "closed-on-forge" })),
        "The issue was closed on the forge"
    );
    assert_eq!(
        label(
            "ticket.closed",
            json!({ "reason": "archived", "note": "stale" })
        ),
        "The ticket was archived: stale"
    );
    assert_eq!(
        label("review.submitted", json!({ "findings": 1 })),
        "The reviewer found 1 finding"
    );
    assert_eq!(
        label("review.submitted", json!({ "findings": 3 })),
        "The reviewer found 3 findings"
    );
    assert_eq!(
        label("run.started", json!({ "stage": "intake" })),
        "An intake run was queued"
    );
    assert_eq!(
        label(
            "run.comments.delivered",
            json!({ "count": 3, "through": 3 })
        ),
        "3 new comments were handed to the agent"
    );
    assert_eq!(
        label(
            "request.commented",
            json!({ "text": "  two\n\nwords  ", "files": 2 })
        ),
        "Comment by maria: two words (2 files)"
    );
    assert_eq!(
        label(
            "request.commented",
            json!({ "text": "x".repeat(81), "files": 1 })
        ),
        format!("Comment by maria: {}… (1 file)", "x".repeat(80))
    );
    assert_eq!(
        label(
            "result.accepted",
            json!({ "auto": {
            "door": "two-way", "criteriaMet": 3, "criteriaTotal": 3, "checks": "passed",
            "sendBackPercent": 12.5, "maxSendBackPercent": 20 } })
        ),
        "Accepted by the factory: two-way, 3/3 met, send-back 13 %"
    );
    assert_eq!(
        label("forge.write.deferred", json!({})),
        "Drafted a question comment: it is sent when the Product is switched on"
    );
}

#[test]
fn timeline_marks_tell_owner_and_factory_decisions_apart() {
    use TimelineKind::{Criteria, Factory, Owner, Run};
    use TimelineTone::{Error, Neutral, Ok, Warn};
    let mark = |event: &AppEvent| {
        let timeline = timeline_of(event);
        (
            timeline.mark.kind,
            timeline.mark.tone,
            timeline.mark.state,
            timeline.enters,
        )
    };
    assert_eq!(
        mark(&ev("run.started", json!({}))),
        (Run, Neutral, Some("Queued"), None)
    );
    assert_eq!(
        mark(&ev("run.failed", json!({}))),
        (Run, Error, Some("Failed"), None)
    );
    assert_eq!(
        mark(&ev("brief.approved", json!({ "by": "owner" }))),
        (Owner, Ok, Some("Approved"), Some(Stage::Build))
    );
    assert_eq!(
        mark(&ev("brief.approved", json!({ "by": "rule" }))),
        (Factory, Ok, Some("By rule"), Some(Stage::Build))
    );
    assert_eq!(
        mark(&plain("result.accepted")),
        (Owner, Ok, Some("Accepted"), Some(Stage::Done))
    );
    let auto = json!({ "auto": { "door": "two-way", "criteriaMet": 3, "criteriaTotal": 3,
        "checks": "passed", "sendBackPercent": 0, "maxSendBackPercent": 20 } });
    assert_eq!(
        mark(&ev("result.accepted", auto)),
        (
            Factory,
            Ok,
            Some("Accepted by the factory"),
            Some(Stage::Done)
        )
    );
    assert_eq!(
        mark(&plain("criteria.dropped")),
        (Criteria, Warn, Some("Dropped"), None)
    );
    assert_eq!(
        mark(&plain("verify.changes")),
        (Run, Warn, Some("Changes asked"), Some(Stage::Build))
    );
    assert_eq!(
        mark(&ev("review.submitted", json!({ "findings": 2 }))),
        (Run, Warn, Some("Findings"), None)
    );
    assert_eq!(
        mark(&ev("checks.finished", json!({ "passed": false }))),
        (Run, Error, Some("Failed"), None)
    );
    assert_eq!(
        mark(&ev("ticket.blocked", json!({ "reason": null }))),
        (Factory, Ok, Some("Unblocked"), None)
    );
    assert_eq!(
        timeline_of(&ev("ticket.closed", json!({ "reason": "closed-on-forge" })))
            .mark
            .kind,
        TimelineKind::Other
    );
    assert_eq!(
        timeline_of(&plain("ticket.closed")).mark.kind,
        TimelineKind::Owner
    );
}

#[test]
fn every_event_type_has_a_mark() {
    let marks: Vec<String> = every_event()
        .iter()
        .map(|event| {
            let timeline = timeline_of(event);
            format!(
                "{}: {} {} {:?} {:?}",
                event.kind(),
                timeline.mark.kind,
                timeline.mark.tone,
                timeline.mark.state,
                timeline.enters.map(Stage::as_str)
            )
        })
        .collect();
    insta::assert_snapshot!(marks.join("\n"));
}

#[test]
fn stuck_is_a_question_with_one_of_three_reasons() {
    for reason in STUCK_REASONS {
        assert!(is_stuck(Some(&card(CardKind::Question, reason))));
    }
    assert_eq!(
        STUCK_REASONS,
        ["failed-runs", "verify-rounds", "reporter-silent"]
    );
    assert!(!is_stuck(None));
    assert!(!is_stuck(Some(&card(CardKind::Question, "disputed"))));
    assert!(!is_stuck(Some(&card(CardKind::Question, "production"))));
    assert!(!is_stuck(Some(&card(CardKind::Brief, "failed-runs"))));
}

#[test]
fn who_has_the_turn_maps_to_a_state() {
    use TicketState::{Agents, None as Nobody, Others, Owner, Stuck};
    let cases = [
        (WaitingOn::Owner, true, false, Stuck),
        (WaitingOn::Owner, false, false, Owner),
        (WaitingOn::Agents, false, true, Agents),
        (WaitingOn::Agents, false, false, Others),
        (WaitingOn::Reporter, false, false, Others),
        (WaitingOn::Author, false, false, Others),
        (WaitingOn::Nobody, false, false, Nobody),
    ];
    for (waiting, stuck, has_run, want) in cases {
        assert_eq!(state_of(waiting, stuck, has_run), want, "{waiting:?}");
    }
    assert_eq!(
        state_of_card(true, true, WaitingOn::Agents, false, true),
        Nobody
    );
    assert_eq!(
        state_of_card(false, true, WaitingOn::Agents, false, true),
        Owner
    );
    assert_eq!(
        state_of_card(false, false, WaitingOn::Agents, false, true),
        Agents
    );
}

struct Case {
    stage: Stage,
    waiting_on: WaitingOn,
    card: Option<Card>,
    parked: Option<&'static str>,
    has_run: bool,
    reviewer: bool,
    claimed: bool,
    no_session: bool,
    question_drafted: bool,
    ended: Option<Ended>,
}

impl Case {
    fn building() -> Self {
        Self {
            stage: Stage::Build,
            waiting_on: WaitingOn::Agents,
            card: None,
            parked: None,
            has_run: true,
            reviewer: false,
            claimed: true,
            no_session: false,
            question_drafted: false,
            ended: None,
        }
    }

    fn status(&self) -> TicketStatus {
        status_of(&StatusInput {
            stage: self.stage,
            waiting_on: self.waiting_on,
            card: self.card.as_ref(),
            parked: self.parked,
            has_run: self.has_run,
            reviewer: self.reviewer,
            claimed: self.claimed,
            no_session: self.no_session,
            question_drafted: self.question_drafted,
            ended: self.ended,
        })
    }
}

#[test]
fn one_status_per_situation() {
    use TicketStatus as S;
    let cases: Vec<(Case, TicketStatus)> = vec![
        (Case::building(), S::Building),
        (
            Case {
                claimed: false,
                ..Case::building()
            },
            S::Queued,
        ),
        (
            Case {
                stage: Stage::Verify,
                claimed: false,
                ..Case::building()
            },
            S::Queued,
        ),
        (
            Case {
                stage: Stage::Verify,
                has_run: false,
                claimed: false,
                ..Case::building()
            },
            S::WaitingForChecks,
        ),
        (
            Case {
                stage: Stage::Verify,
                ..Case::building()
            },
            S::Verifying,
        ),
        (
            Case {
                stage: Stage::Verify,
                reviewer: true,
                ..Case::building()
            },
            S::Reviewing,
        ),
        (
            Case {
                stage: Stage::Verify,
                reviewer: true,
                claimed: false,
                ..Case::building()
            },
            S::Queued,
        ),
        (
            Case {
                stage: Stage::Ship,
                has_run: false,
                claimed: false,
                ..Case::building()
            },
            S::WaitingForDeploy,
        ),
        (
            Case {
                waiting_on: WaitingOn::Reporter,
                stage: Stage::Intake,
                has_run: false,
                ..Case::building()
            },
            S::ReporterAsked,
        ),
        (
            Case {
                waiting_on: WaitingOn::Reporter,
                stage: Stage::Intake,
                has_run: false,
                question_drafted: true,
                ..Case::building()
            },
            S::QuestionDrafted,
        ),
        (
            Case {
                waiting_on: WaitingOn::Owner,
                card: Some(card(CardKind::Brief, "backlog")),
                ..Case::building()
            },
            S::BriefNeedsApproval,
        ),
        (
            Case {
                waiting_on: WaitingOn::Owner,
                card: Some(card(CardKind::Result, "result")),
                ..Case::building()
            },
            S::ResultReady,
        ),
        (
            Case {
                waiting_on: WaitingOn::Owner,
                card: Some(card(CardKind::Question, "disputed")),
                ..Case::building()
            },
            S::Question,
        ),
        (
            Case {
                waiting_on: WaitingOn::Owner,
                card: Some(card(CardKind::Question, "verify-rounds")),
                ..Case::building()
            },
            S::VerifyRounds,
        ),
        (
            Case {
                waiting_on: WaitingOn::Owner,
                card: Some(card(CardKind::Question, "failed-runs")),
                ..Case::building()
            },
            S::FailedRuns,
        ),
        (
            Case {
                waiting_on: WaitingOn::Owner,
                card: Some(card(CardKind::Question, "reporter-silent")),
                ..Case::building()
            },
            S::ReporterSilent,
        ),
        (
            Case {
                waiting_on: WaitingOn::Owner,
                card: Some(card(CardKind::Question, "parked")),
                ..Case::building()
            },
            S::ParkedOnNeed,
        ),
        (
            Case {
                waiting_on: WaitingOn::Nobody,
                parked: Some("limit"),
                ..Case::building()
            },
            S::Parked,
        ),
        (
            Case {
                waiting_on: WaitingOn::Nobody,
                stage: Stage::Done,
                ended: Some(Ended::Accepted),
                ..Case::building()
            },
            S::Accepted,
        ),
        (
            Case {
                waiting_on: WaitingOn::Nobody,
                stage: Stage::Done,
                ended: Some(Ended::Closed),
                ..Case::building()
            },
            S::Closed,
        ),
        (
            Case {
                stage: Stage::Verify,
                waiting_on: WaitingOn::Author,
                has_run: false,
                claimed: false,
                ..Case::building()
            },
            S::WaitingOnAuthor,
        ),
    ];
    for (case, want) in cases {
        assert_eq!(case.status(), want);
    }
}

#[test]
fn the_stage_names_the_status_when_no_rule_applies() {
    let running = |stage| {
        Case {
            stage,
            has_run: false,
            claimed: false,
            ..Case::building()
        }
        .status()
    };
    assert_eq!(running(Stage::Intake), TicketStatus::Triaging);
    assert_eq!(running(Stage::Brief), TicketStatus::DraftingBrief);
    assert_eq!(running(Stage::Build), TicketStatus::Building);
    assert_eq!(running(Stage::Done), TicketStatus::Closed);
    assert_eq!(TicketStatus::WORDS.len(), 22);
}

#[test]
fn a_run_no_session_will_claim_waits_for_a_session() {
    let verify = |over: Case| Case {
        stage: Stage::Verify,
        reviewer: true,
        ..over
    };
    assert_eq!(verify(Case::building()).status(), TicketStatus::Reviewing);
    assert_eq!(
        verify(Case {
            claimed: false,
            ..Case::building()
        })
        .status(),
        TicketStatus::Queued
    );
    assert_eq!(
        verify(Case {
            claimed: false,
            no_session: true,
            ..Case::building()
        })
        .status(),
        TicketStatus::WaitingForSession
    );
    assert_eq!(
        Case {
            claimed: false,
            no_session: true,
            ..Case::building()
        }
        .status(),
        TicketStatus::WaitingForSession
    );
    assert_eq!(
        verify(Case {
            no_session: true,
            ..Case::building()
        })
        .status(),
        TicketStatus::Reviewing
    );
    assert_eq!(
        verify(Case {
            claimed: false,
            no_session: true,
            parked: Some("limit"),
            ..Case::building()
        })
        .status(),
        TicketStatus::Parked
    );
}

#[test]
fn retired_events_still_have_words() {
    assert_eq!(
        label_of(&plain("production.approved")),
        "The owner approved production"
    );
    assert_eq!(EventType::WORDS.len(), 48);
}

use bauherr_core::events::{EventType, Stage};
use bauherr_core::lifecycle::CardKind;
use bauherr_core::runs::schema::RunStatus;
use bauherr_core::state::Card;
use bauherr_core::views::card_meta::{
    DetailInput, StageMove, back_from_of, back_move_of, detail_of, progress_of, silent_minutes_of,
};
use bauherr_core::views::reorder::{Ranked, rank_changes};
use bauherr_core::views::run_health::{HealthAction, HealthRun, HealthWord, run_health};
use bauherr_core::views::status::WaitingOn;

use crate::support::at;

fn trail(types: &[EventType]) -> Vec<StageMove> {
    types
        .iter()
        .zip(0..)
        .map(|(kind, minute)| StageMove {
            kind: *kind,
            at: at(minute),
        })
        .collect()
}

#[test]
fn progress_is_the_latest_plan_step_over_the_steps_of_the_brief() {
    let step = |step, of| progress_of(step, of).map(|p| (p.step, p.of));
    assert_eq!(step(Some(2), 5), Some((2, 5)));
    assert_eq!(step(None, 5), None);
    assert_eq!(step(Some(2), 0), None);
    assert_eq!(step(Some(7), 4), Some((4, 4)));
}

#[test]
fn silence_counts_whole_minutes_after_ten() {
    assert_eq!(silent_minutes_of(Some(12 * 60_000 + 30_000)), Some(12));
    assert_eq!(silent_minutes_of(Some(10 * 60_000)), Some(10));
    assert_eq!(silent_minutes_of(Some(9 * 60_000 + 59_000)), None);
    assert_eq!(silent_minutes_of(None), None);
}

#[test]
fn a_move_back_names_the_stage_it_left() {
    use EventType::{
        BriefApproved, BriefChangesRequested, BuildSubmitted, IntakeAccepted, ResultSentBack,
        VerifyChanges, VerifyPassed,
    };
    let back = |types: &[EventType], adopted| {
        back_move_of(&trail(types), adopted).map(|b| (b.from, b.at, b.now))
    };
    assert_eq!(
        back(
            &[IntakeAccepted, BriefApproved, BuildSubmitted, VerifyChanges],
            false
        ),
        Some((Stage::Verify, at(3), Stage::Build))
    );
    assert_eq!(
        back(
            &[BriefApproved, BuildSubmitted, VerifyPassed, ResultSentBack],
            false
        )
        .map(|(from, _, now)| (from, now)),
        Some((Stage::Ship, Stage::Build))
    );
    assert_eq!(
        back(
            &[IntakeAccepted, BriefApproved, BriefChangesRequested],
            false
        )
        .map(|(from, _, now)| (from, now)),
        Some((Stage::Build, Stage::Brief))
    );
    assert_eq!(back(&[IntakeAccepted, BriefChangesRequested], false), None);
    assert_eq!(
        back(
            &[BriefApproved, BuildSubmitted, VerifyChanges, BuildSubmitted],
            false
        ),
        None
    );
    assert_eq!(back(&[BriefApproved, VerifyChanges], true), None);
}

#[test]
fn a_move_back_counts_only_where_the_ticket_still_sits() {
    let moves = trail(&[
        EventType::BriefApproved,
        EventType::BuildSubmitted,
        EventType::VerifyChanges,
    ]);
    let from = back_from_of(&moves, false, Stage::Build).unwrap();
    assert_eq!(
        (from.stage, from.at.as_str()),
        (Stage::Verify, "2026-11-01T00:02:00.000Z")
    );
    assert_eq!(back_from_of(&moves, false, Stage::Verify), None);
}

#[test]
fn the_detail_line_is_parked_then_step_then_round() {
    let card = |reason: &str| Card {
        card: CardKind::Question,
        reason: reason.to_owned(),
        options: Vec::new(),
        text: Some("later".to_owned()),
        suggestion: None,
    };
    let parked = card("parked");
    let base = DetailInput {
        card: None,
        stage: Stage::Build,
        waiting_on: WaitingOn::Agents,
        run_step: None,
        reporter_round: None,
        verify_rounds: 0,
    };
    assert_eq!(
        detail_of(&DetailInput {
            card: Some(&parked),
            run_step: Some("x"),
            ..base
        }),
        Some("Parked: later (build)".to_owned())
    );
    assert_eq!(
        detail_of(&DetailInput {
            run_step: Some("reading"),
            reporter_round: Some(2),
            ..base
        }),
        Some("reading".to_owned())
    );
    assert_eq!(
        detail_of(&DetailInput {
            waiting_on: WaitingOn::Reporter,
            reporter_round: Some(2),
            ..base
        }),
        Some("Question round 2".to_owned())
    );
    assert_eq!(
        detail_of(&DetailInput {
            verify_rounds: 2,
            ..base
        }),
        Some("Round 3".to_owned())
    );
    assert_eq!(
        detail_of(&DetailInput {
            verify_rounds: 2,
            stage: Stage::Ship,
            ..base
        }),
        None
    );
}

fn health(
    status: RunStatus,
    error: Option<&str>,
    session: bool,
    silent_minutes: i64,
) -> (HealthWord, String, Option<HealthAction>) {
    let now = at(0);
    let run = HealthRun {
        status,
        role: "builder",
        error,
        updated_at: now - chrono::TimeDelta::minutes(silent_minutes),
    };
    let health = run_health(&run, session, now);
    (health.word, health.sentence, health.action)
}

#[test]
fn a_queued_run_without_a_session_offers_to_connect_one() {
    assert_eq!(
        health(RunStatus::Queued, None, false, 1),
        (
            HealthWord::WaitingForSession,
            "No builder session is connected. This run starts when one claims it.".to_owned(),
            Some(HealthAction::Connect)
        )
    );
    let (word, _, action) = health(RunStatus::Queued, None, true, 1);
    assert_eq!((word, action), (HealthWord::Working, None));
}

#[test]
fn a_claimed_run_is_stuck_after_ten_silent_minutes() {
    assert_eq!(
        health(RunStatus::Claimed, None, false, 9),
        (
            HealthWord::Working,
            "Working. Last sign of life 9 min ago.".to_owned(),
            None
        )
    );
    assert_eq!(
        health(RunStatus::Claimed, None, false, 10),
        (
            HealthWord::Stuck,
            "No sign of life for 10 min. The agent may have stopped.".to_owned(),
            None
        )
    );
}

#[test]
fn a_finished_failed_expired_or_released_run_says_so() {
    assert_eq!(
        health(RunStatus::Submitted, None, false, 1).0,
        HealthWord::Finished
    );
    assert_eq!(
        health(
            RunStatus::Failed,
            Some("The build agent stopped."),
            false,
            1
        ),
        (
            HealthWord::Failed,
            "The run failed: The build agent stopped.".to_owned(),
            Some(HealthAction::Ticket)
        )
    );
    assert_eq!(
        health(RunStatus::Expired, None, false, 1).1,
        "The run expired."
    );
    assert_eq!(
        health(RunStatus::Released, Some(""), false, 1).1,
        "The run was released before it finished."
    );
}

fn stage(ranks: &[f64]) -> Vec<Ranked> {
    ranks
        .iter()
        .zip(1..)
        .map(|(rank, id)| Ranked { id, rank: *rank })
        .collect()
}

fn pairs(changes: Option<Vec<Ranked>>) -> Option<Vec<(i64, f64)>> {
    changes.map(|changes| changes.into_iter().map(|c| (c.id, c.rank)).collect())
}

#[test]
fn a_move_writes_one_rank_between_the_new_neighbours_when_there_is_room() {
    assert_eq!(
        pairs(rank_changes(&stage(&[1.0, 2.0, 3.0]), 3, Some(1))),
        Some(vec![(3, 1.5)])
    );
}

#[test]
fn a_move_to_an_end_writes_one_rank_beyond_it() {
    let three = stage(&[1.0, 2.0, 3.0]);
    assert_eq!(pairs(rank_changes(&three, 3, None)), Some(vec![(3, 0.0)]));
    assert_eq!(
        pairs(rank_changes(&three, 2, Some(3))),
        Some(vec![(2, 4.0)])
    );
    assert_eq!(
        pairs(rank_changes(&three, 1, Some(3))),
        Some(vec![(1, 4.0)])
    );
}

#[test]
fn equal_ranks_renumber_the_stage_but_the_ends_write_one_rank() {
    let zeros = stage(&[0.0, 0.0, 0.0]);
    assert_eq!(
        pairs(rank_changes(&zeros, 3, Some(1))),
        Some(vec![(3, 1.0), (2, 2.0)])
    );
    assert_eq!(pairs(rank_changes(&zeros, 3, None)), Some(vec![(3, -1.0)]));
}

#[test]
fn a_gap_that_cannot_be_halved_renumbers() {
    let next = 1.0 + f64::EPSILON;
    assert_eq!(
        pairs(rank_changes(&stage(&[1.0, next, 5.0]), 3, Some(1))),
        Some(vec![(3, 2.0), (2, 3.0)])
    );
}

#[test]
fn a_card_that_is_already_there_changes_nothing() {
    let zeros = stage(&[0.0, 0.0, 0.0]);
    assert_eq!(pairs(rank_changes(&zeros, 2, Some(1))), Some(vec![]));
    assert_eq!(pairs(rank_changes(&zeros, 1, None)), Some(vec![]));
}

#[test]
fn a_card_or_neighbour_outside_the_stage_is_refused() {
    assert_eq!(rank_changes(&stage(&[1.0, 2.0]), 9, None), None);
    assert_eq!(rank_changes(&stage(&[1.0, 2.0]), 1, Some(9)), None);
}

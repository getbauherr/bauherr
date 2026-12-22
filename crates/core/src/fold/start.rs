use super::{end_intake_run, end_run, enter, submitted};
use crate::events::{AppEvent, Closed, Stage};
use crate::state::{BriefState, FoldOptions, LiveRun, Reporter, State};

pub(super) fn intake(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::IntakeAccepted {} => enter(end_intake_run(state), Stage::Brief),
        AppEvent::IntakeAsked { round } => State {
            reporter: Reporter {
                rounds: *round,
                waiting: true,
                reminded: false,
            },
            ..end_intake_run(state)
        },
        AppEvent::IntakeDisputed {} => end_intake_run(state),
        AppEvent::ReporterReminded {} => State {
            reporter: Reporter {
                reminded: true,
                ..state.reporter
            },
            ..state
        },
        AppEvent::ReporterReplied {} | AppEvent::ReporterSilent {} => State {
            reporter: Reporter {
                waiting: false,
                ..state.reporter
            },
            ..state
        },
        AppEvent::IntakeClosed { reason } => State {
            closed: Some(*reason),
            ..state
        },
        _ => return None,
    })
}

pub(super) fn runs(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::RunStarted {
            stage,
            run_id,
            fingerprint,
        } => State {
            run: Some(LiveRun {
                stage: *stage,
                run_id: run_id.clone(),
                fingerprint: fingerprint.clone(),
            }),
            note: None,
            ..state
        },
        AppEvent::RunFailed {
            stage,
            run_id,
            reason,
        }
        | AppEvent::RunExpired {
            stage,
            run_id,
            reason,
        } => State {
            failed_runs: state.failed_runs + 1,
            merge_refused: state.merge_refused || run_id == "merge",
            failure: if *stage == Stage::Brief {
                Some(reason.clone())
            } else {
                state.failure.clone()
            },
            ..end_run(state, run_id)
        },
        AppEvent::RunReleased { run_id, .. } => end_run(state, run_id),
        _ => return None,
    })
}

pub(super) fn owner(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::OwnerNote { note } => State {
            note: Some(note.clone()),
            ..state
        },
        AppEvent::TicketClosed { reason, .. } => State {
            closed: Some(*reason),
            ..state
        },
        AppEvent::TicketRestored {} => {
            if matches!(state.closed, Some(Closed::Archived | Closed::ClosedOnForge)) {
                State {
                    closed: None,
                    card: None,
                    run: None,
                    failed_runs: 0,
                    merge_refused: false,
                    sent_back_after_merge: false,
                    ..state
                }
            } else {
                state
            }
        }
        AppEvent::TicketDoneElsewhere {} => enter(state, Stage::Done),
        AppEvent::TicketBlocked { reason } => State {
            blocked_reason: reason.clone(),
            ..state
        },
        _ => return None,
    })
}

fn back_to_brief(state: State, note: &str) -> State {
    State {
        brief: BriefState::Submitted,
        returned: true,
        card: None,
        run: None,
        verify_rounds: 0,
        extra_rounds: 0,
        rewriting: true,
        failure: None,
        note: Some(note.to_owned()),
        ..enter(state, Stage::Brief)
    }
}

pub(super) fn brief(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::BriefSubmitted { run_id } => State {
            brief: BriefState::Submitted,
            rewriting: false,
            ..submitted(state, run_id)
        },
        AppEvent::BriefApproved { .. } => {
            let stage = if state.adopted {
                Stage::Verify
            } else {
                Stage::Build
            };
            State {
                brief: BriefState::Approved,
                returned: false,
                ..enter(state, stage)
            }
        }
        AppEvent::BriefChangesRequested { note } => {
            if state.brief == BriefState::Approved {
                back_to_brief(state, note)
            } else {
                State {
                    note: Some(note.clone()),
                    rewriting: true,
                    failure: None,
                    ..state
                }
            }
        }
        AppEvent::BriefDiscarded {} => State {
            closed: Some(Closed::Discarded),
            ..state
        },
        _ => return None,
    })
}

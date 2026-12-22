//! The state machine: the event log of a Ticket folded to its `State`.

use crate::decisions::{DROP_CRITERIA, question_key, with_verify_exits};
use crate::events::{AppEvent, Closed, Stage};
use crate::lifecycle::CardKind;
use crate::state::{
    AlreadyDone, BriefState, Card, Checks, Conflict, DeployStalled, FoldOptions, LiveRun, Patch,
    Reporter, State, Verdict,
};

type Reducer = fn(&State, &AppEvent, FoldOptions) -> Option<State>;

pub fn conflict_note(base: &str) -> String {
    format!(
        "The pull request conflicts with {base}. Rebase onto it, resolve the conflicts, run the checks and \
         submit again. Do not change anything else."
    )
}

fn enter(state: State, stage: Stage) -> State {
    if stage == state.stage {
        state
    } else {
        State {
            stage,
            failed_runs: 0,
            merge_refused: false,
            ..state
        }
    }
}

fn end_run(state: State, run_id: &str) -> State {
    if state.run.as_ref().is_some_and(|run| run.run_id == run_id) {
        State { run: None, ..state }
    } else {
        state
    }
}

fn submitted(state: State, run_id: &str) -> State {
    State {
        failed_runs: 0,
        merge_refused: false,
        failure: None,
        ..end_run(state, run_id)
    }
}

fn end_intake_run(state: State) -> State {
    match state
        .run
        .as_ref()
        .filter(|run| run.stage == Stage::Intake)
        .map(|run| run.run_id.clone())
    {
        Some(run_id) => submitted(state, &run_id),
        None => state,
    }
}

fn pending(options: FoldOptions) -> Checks {
    if options.required_checks {
        Checks::Pending
    } else {
        Checks::None
    }
}

fn intake(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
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

fn runs(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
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

fn owner(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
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

fn brief(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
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

fn has_patch(state: &State, patch_id: &str) -> bool {
    state
        .patch
        .as_ref()
        .is_some_and(|patch| patch.id == patch_id)
}

fn adopt(state: State, patch: Patch, options: FoldOptions) -> State {
    let stage = if matches!(state.stage, Stage::Intake | Stage::Brief) {
        Stage::Brief
    } else {
        Stage::Verify
    };
    State {
        adopted: true,
        waiting_author: false,
        patch: Some(patch),
        reviewed: None,
        conflict: None,
        checks: pending(options),
        verdict: None,
        accepted: false,
        overridden: false,
        ..enter(state, stage)
    }
}

fn conflicted(state: State, patch_id: &str, base: &str) -> State {
    if !has_patch(&state, patch_id) {
        return state;
    }
    let conflict = Conflict {
        patch_id: patch_id.to_owned(),
        base: base.to_owned(),
    };
    let stale = State {
        conflict: Some(conflict),
        reviewed: None,
        verdict: None,
        accepted: false,
        ..state
    };
    if stale.adopted {
        return State {
            waiting_author: true,
            ..enter(stale, Stage::Verify)
        };
    }
    State {
        note: Some(conflict_note(base)),
        ..enter(stale, Stage::Build)
    }
}

fn updated(state: &State, event: &AppEvent, options: FoldOptions) -> Option<State> {
    let AppEvent::PullUpdated { patch_id, head_sha } = event else {
        return None;
    };
    let state = state.clone();
    let Some(patch) = state.patch.clone().filter(|patch| patch.id == *patch_id) else {
        return Some(state);
    };
    let verdict = state.verdict.clone().map(|verdict| Verdict {
        head_sha: head_sha.clone(),
        ..verdict
    });
    Some(State {
        patch: Some(Patch {
            head_sha: head_sha.clone(),
            ..patch
        }),
        verdict,
        checks: pending(options),
        ..state
    })
}

fn rebuilt(state: State, run_id: &str, latest: Patch, options: FoldOptions) -> State {
    let fresh = State {
        merged: false,
        merge_sha: None,
        deployed: false,
        deploy_stalled: None,
        accepted: false,
        overridden: false,
        ..submitted(state, run_id)
    };
    State {
        patch: Some(latest),
        reviewed: None,
        conflict: None,
        checks: pending(options),
        verdict: None,
        ..enter(fresh, Stage::Verify)
    }
}

fn patch(state: &State, event: &AppEvent, options: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::BuildSubmitted {
            run_id,
            patch_id,
            head_sha,
            pr,
        } => rebuilt(
            state,
            run_id,
            Patch {
                id: patch_id.clone(),
                pr: *pr,
                head_sha: head_sha.clone(),
            },
            options,
        ),
        AppEvent::BuildAlreadyDone {
            run_id,
            by,
            evidence,
        } => State {
            already_done: Some(AlreadyDone {
                by: by.clone(),
                evidence: evidence.clone(),
            }),
            ..submitted(state, run_id)
        },
        AppEvent::PullAdopted {
            pr,
            head_sha,
            patch_id,
        } => adopt(
            state,
            Patch {
                id: patch_id.clone(),
                pr: *pr,
                head_sha: head_sha.clone(),
            },
            options,
        ),
        AppEvent::PullConflicted { patch_id, base } => conflicted(state, patch_id, base),
        AppEvent::ChecksFinished { patch_id, passed } => {
            if has_patch(&state, patch_id) {
                State {
                    checks: if *passed {
                        Checks::Passed
                    } else {
                        Checks::Failed
                    },
                    ..state
                }
            } else {
                state
            }
        }
        _ => return None,
    })
}

fn verdict_of(patch_id: &str, head_sha: &str) -> Verdict {
    Verdict {
        patch_id: patch_id.to_owned(),
        head_sha: head_sha.to_owned(),
    }
}

fn verify(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::ReviewSubmitted {
            run_id, patch_id, ..
        } => State {
            reviewed: Some(patch_id.clone()),
            ..submitted(state, run_id)
        },
        AppEvent::VerifyPassed {
            run_id,
            patch_id,
            head_sha,
        } => State {
            verdict: Some(verdict_of(patch_id, head_sha)),
            waiting_author: false,
            ..enter(submitted(state, run_id), Stage::Ship)
        },
        AppEvent::VerifyOverridden { patch_id, head_sha } => {
            if !has_patch(&state, patch_id) {
                return Some(state);
            }
            State {
                verdict: Some(verdict_of(patch_id, head_sha)),
                overridden: true,
                waiting_author: false,
                ..enter(
                    State {
                        failed_runs: 0,
                        merge_refused: false,
                        ..state
                    },
                    Stage::Ship,
                )
            }
        }
        AppEvent::VerifyChanges { run_id, .. } => {
            let rounds = state.verify_rounds + 1;
            let rounded = State {
                verify_rounds: rounds,
                verdict: None,
                ..submitted(state, run_id)
            };
            if rounded.adopted {
                State {
                    waiting_author: true,
                    ..rounded
                }
            } else {
                enter(rounded, Stage::Build)
            }
        }
        _ => return None,
    })
}

fn shipped(state: &State, options: FoldOptions) -> bool {
    !state.adopted || (state.merged && (!options.deploy_checks || state.deployed))
}

fn finished(state: State, options: FoldOptions) -> State {
    if state.accepted && shipped(&state, options) {
        enter(state, Stage::Done)
    } else {
        state
    }
}

fn merged(state: State, sha: &str, options: FoldOptions) -> State {
    let merge_sha = Some(sha.to_owned());
    if !state.adopted {
        return State {
            merged: true,
            merge_sha,
            ..state
        };
    }
    let entered = if state.stage == Stage::Verify {
        enter(state, Stage::Ship)
    } else {
        state
    };
    finished(
        State {
            merged: true,
            merge_sha,
            ..entered
        },
        options,
    )
}

fn sent_back(state: State, note: &str) -> State {
    let note = Some(note.to_owned());
    let after = state.sent_back_after_merge || state.merged;
    if !state.adopted {
        return State {
            sent_back_after_merge: after,
            accepted: false,
            note,
            ..enter(state, Stage::Build)
        };
    }
    if state.merged {
        return State {
            sent_back_after_merge: after,
            adopted: false,
            accepted: false,
            verdict: None,
            note,
            ..enter(state, Stage::Build)
        };
    }
    State {
        accepted: false,
        verdict: None,
        waiting_author: true,
        note,
        ..enter(state, Stage::Verify)
    }
}

fn ship(state: &State, event: &AppEvent, options: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::ShipMerged { sha } => merged(state, sha, options),
        AppEvent::ShipDeployStalled { reason, checks } => State {
            deploy_stalled: Some(DeployStalled {
                reason: *reason,
                checks: checks.clone(),
            }),
            ..state
        },
        AppEvent::ShipDeployed {} => {
            let deployed = State {
                deployed: true,
                deploy_stalled: None,
                ..state
            };
            if deployed.adopted {
                finished(deployed, options)
            } else {
                deployed
            }
        }
        AppEvent::ResultAccepted { .. } => finished(
            State {
                accepted: true,
                sent_back_after_merge: false,
                ..state
            },
            options,
        ),
        AppEvent::ResultSentBack { note } => sent_back(state, note),
        _ => return None,
    })
}

fn reverified(state: State, option: &str) -> State {
    if option == DROP_CRITERIA
        && state
            .card
            .as_ref()
            .is_some_and(|card| card.reason == "verify-rounds")
    {
        let rounds = (state.verify_rounds - 1).max(0);
        State {
            verify_rounds: rounds,
            waiting_author: false,
            ..enter(state, Stage::Verify)
        }
    } else {
        state
    }
}

fn questions(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
    let state = state.clone();
    Some(match event {
        AppEvent::QuestionAsked {
            reason,
            options,
            text,
            suggestion,
        } => {
            let key = text.as_deref().map(question_key);
            let exits = reason == "agent" && state.stage == Stage::Verify && state.patch.is_some();
            let repeated = key.as_ref().is_some_and(|key| state.asked.contains(key));
            let options = if exits {
                with_verify_exits(options, repeated)
            } else {
                options.clone()
            };
            let mut asked = state.asked.clone();
            asked.extend(key);
            State {
                asked,
                card: Some(Card {
                    card: CardKind::Question,
                    reason: reason.clone(),
                    options,
                    text: text.clone(),
                    suggestion: suggestion.clone(),
                }),
                ..state
            }
        }
        AppEvent::QuestionAnswered { option } => {
            let extra = state.extra_rounds + i64::from(option == "one-more-round");
            State {
                card: None,
                failure: None,
                already_done: None,
                deploy_stalled: None,
                failed_runs: 0,
                merge_refused: false,
                extra_rounds: extra,
                ..reverified(state, option)
            }
        }
        _ => return None,
    })
}

const REDUCERS: [Reducer; 9] = [
    intake, runs, owner, brief, patch, updated, verify, ship, questions,
];

fn is_skipped(event: &AppEvent) -> bool {
    match event {
        AppEvent::RequestCommented { .. }
        | AppEvent::RunCommentsDelivered { .. }
        | AppEvent::BriefRefined { .. }
        | AppEvent::BriefRefineFailed { .. }
        | AppEvent::ForgeWriteStarted { .. }
        | AppEvent::ForgeWriteDone { .. }
        | AppEvent::ForgeWriteFailed { .. }
        | AppEvent::ForgeWriteDeferred { .. }
        | AppEvent::ProductionApproved {}
        | AppEvent::ProductionHeld {} => true,
        AppEvent::QuestionAsked { reason, .. } => reason == "production",
        _ => false,
    }
}

pub fn reduce(state: &State, event: &AppEvent, options: FoldOptions) -> State {
    if is_skipped(event) {
        return state.clone();
    }
    let next = REDUCERS
        .iter()
        .find_map(|reducer| reducer(state, event, options));
    State {
        last: Some(event.kind()),
        ..next.unwrap_or_else(|| state.clone())
    }
}

pub fn fold<'a>(events: impl IntoIterator<Item = &'a AppEvent>, options: FoldOptions) -> State {
    events.into_iter().fold(State::default(), |state, event| {
        reduce(&state, event, options)
    })
}

use super::patch::has_patch;
use super::{enter, submitted};
use crate::decisions::{DROP_CRITERIA, question_key, with_verify_exits};
use crate::events::{AppEvent, Stage};
use crate::lifecycle::CardKind;
use crate::state::{Card, DeployStalled, FoldOptions, State, Verdict};

fn verdict_of(patch_id: &str, head_sha: &str) -> Verdict {
    Verdict {
        patch_id: patch_id.to_owned(),
        head_sha: head_sha.to_owned(),
    }
}

pub(super) fn verify(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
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

pub(super) fn ship(state: &State, event: &AppEvent, options: FoldOptions) -> Option<State> {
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

pub(super) fn questions(state: &State, event: &AppEvent, _: FoldOptions) -> Option<State> {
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

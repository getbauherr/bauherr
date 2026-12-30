use super::{conflict_note, enter, pending, submitted};
use crate::events::{AppEvent, Stage};
use crate::state::{AlreadyDone, Checks, Conflict, FoldOptions, Patch, State, Verdict};

pub(super) fn has_patch(state: &State, patch_id: &str) -> bool {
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

pub(super) fn updated(state: &State, event: &AppEvent, options: FoldOptions) -> Option<State> {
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

pub(super) fn patch(state: &State, event: &AppEvent, options: FoldOptions) -> Option<State> {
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

//! The state machine: the event log of a Ticket folded to its `State`.

mod close;
mod patch;
mod start;

use crate::events::{AppEvent, Stage};
use crate::state::{Checks, FoldOptions, State};
use close::{questions, ship, verify};
use patch::{patch, updated};
use start::{brief, intake, owner, runs};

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

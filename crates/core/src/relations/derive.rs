use crate::events::Stage;
use crate::lifecycle::{Blocker, BlockerState};
use crate::state::State;

/// How a blocker stands, from its record's state; `None` once it is merged or done.
pub fn state_of(state: &State) -> Option<BlockerState> {
    if state.merged || state.stage == Stage::Done {
        return None;
    }
    match state.closed {
        None => Some(BlockerState::Open),
        Some(crate::events::Closed::Discarded) => Some(BlockerState::Discarded),
        Some(_) => Some(BlockerState::Closed),
    }
}

/// The blocker a mirrored issue makes: by its record's state, or by being open when it has no record.
pub fn blocker_of(number: i64, open: bool, record: Option<&State>) -> Option<Blocker> {
    let state = match record {
        Some(state) => state_of(state),
        None => open.then_some(BlockerState::Open),
    };
    state.map(|state| Blocker { number, state })
}

/// A part of an epic: a ticket that is part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub item_id: i64,
    pub number: i64,
    pub title: String,
    pub open: bool,
    pub stage: Option<String>,
    pub record_id: Option<i64>,
    pub finished: bool,
}

/// A part is finished when its record is done or closed, or without a record when its issue is closed.
pub fn part_finished(open: bool, record: Option<&State>) -> bool {
    record.map_or(!open, |state| {
        state.stage == Stage::Done || state.closed.is_some()
    })
}

pub fn parts_unfinished(parts: &[Part]) -> Vec<i64> {
    parts
        .iter()
        .filter(|part| !part.finished)
        .map(|part| part.number)
        .collect()
}

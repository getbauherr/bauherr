use super::{
    AGENT_ASK, BACK_TO_BRIEF, DISCARDING, DROP_CRITERIA, DecisionEntry, DecisionInput, STOPPED_ASK,
    VERIFY_EXITS, WORKING_ASK, agent_entry, entry, note_event,
};
use crate::events::{AppEvent, CloseReason};
use crate::lifecycle::{CardKind, Step, WaitOn, can_go_back};
use crate::record::schema::TicketRecord;
use crate::stages::Effect;
use crate::state::State;

/// Adds the owner's comment as a note after the first event, unless the entry takes the note itself.
pub fn with_comment(entry: &DecisionEntry, mut events: Vec<AppEvent>, note: &str) -> Vec<AppEvent> {
    if !(entry.needs_note || entry.keeps_note || note.is_empty()) {
        events.insert(events.len().min(1), note_event(note));
    }
    events
}

/// What the Ticket asks the owner now, as a key of `ASKS`.
pub fn asked_of(step: &Step, state: &State) -> Option<String> {
    match step {
        Step::Card {
            card: CardKind::Question,
            reason,
            ..
        } => Some(format!("question:{reason}")),
        Step::Card { card, .. } => Some(card.as_str().to_owned()),
        Step::Wait { on: WaitOn::Owner } => state
            .card
            .as_ref()
            .map(|card| format!("question:{}", card.reason)),
        _ => can_go_back(state).then(|| WORKING_ASK.to_owned()),
    }
}

/// The entry of a choice as the Ticket stands: going back needs an unmerged build or verify, and
/// a way out of verify must be on the agent's card.
pub fn entry_for(asked: &str, choice: &str, state: &State) -> Option<DecisionEntry> {
    let offered = |choice: &str| {
        state
            .card
            .as_ref()
            .is_some_and(|card| card.options.iter().any(|o| o == choice))
    };
    if (asked == AGENT_ASK || asked == STOPPED_ASK)
        && choice == BACK_TO_BRIEF
        && !can_go_back(state)
    {
        return None;
    }
    if asked != AGENT_ASK {
        return entry(asked, choice);
    }
    if VERIFY_EXITS.contains(&choice) && !offered(choice) {
        return None;
    }
    entry(asked, choice).or_else(|| agent_entry(state.card.as_ref(), choice))
}

pub fn events_of(
    entry: &DecisionEntry,
    state: &State,
    note: &str,
    criteria: &[String],
) -> Vec<AppEvent> {
    let patch = state.patch.as_ref();
    let input = DecisionInput {
        note: note.to_owned(),
        criteria: criteria.to_vec(),
        patch_id: patch.map(|patch| patch.id.clone()).unwrap_or_default(),
        head_sha: patch
            .map(|patch| patch.head_sha.clone())
            .unwrap_or_default(),
        question: state
            .card
            .as_ref()
            .and_then(|card| card.text.clone())
            .unwrap_or_default(),
    };
    with_comment(entry, entry.events(&input), note)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecisionError {
    #[error("{0}")]
    StaleDecision(String),
    #[error("{0}")]
    InvalidDecision(String),
    #[error("{0}")]
    NotAllowedToDecide(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub role: String,
    pub workspace_ids: Vec<i64>,
    pub name: Option<String>,
}

pub fn may_decide(person: &Person, workspace: i64) -> bool {
    matches!(person.role.as_str(), "admin" | "bauherr") && person.workspace_ids.contains(&workspace)
}

/// The criteria a decision drops: only `drop-criteria` names any, distinct active ones, never all.
pub fn dropped_of(
    choice: &str,
    criteria: &[String],
    record: &TicketRecord,
) -> Result<Vec<String>, DecisionError> {
    let invalid = |message: String| Err(DecisionError::InvalidDecision(message));
    if choice != DROP_CRITERIA {
        if criteria.is_empty() {
            return Ok(Vec::new());
        }
        return invalid(format!(
            "Only {DROP_CRITERIA} names criteria: leave criteria out of {choice}."
        ));
    }
    let active: Vec<&str> = record
        .criteria
        .iter()
        .map(|criterion| criterion.id.as_str())
        .collect();
    let distinct = criteria
        .iter()
        .enumerate()
        .all(|(at, id)| !criteria[..at].contains(id));
    let known = criteria.iter().all(|id| active.contains(&id.as_str()));
    if criteria.is_empty() || !distinct || !known {
        let ids = active.join(", ");
        return invalid(format!(
            "{DROP_CRITERIA} needs distinct ids of active criteria ({ids}): pick from them."
        ));
    }
    if criteria.len() == active.len() {
        return invalid(
            "Dropping every criterion leaves nothing to verify: keep at least one.".to_owned(),
        );
    }
    Ok(criteria.to_vec())
}

/// What the forge is told when the owner archives or discards a Ticket; `verb` is `Archived` or `Discarded`.
pub fn not_planned(verb: &str, person: &Person, note: Option<&str>) -> Vec<Effect> {
    let name = person.name.as_deref().unwrap_or("the owner");
    let cite = note.map(|note| format!(": {note}")).unwrap_or_default();
    vec![
        Effect::Question {
            body: format!("{verb} by {name}{cite}."),
        },
        Effect::Close {
            reason: CloseReason::NotPlanned,
        },
    ]
}

/// The forge effects of discarding from an ask that closes the issue as not planned.
pub fn discard_effects(asked: Option<&str>, choice: &str, person: &Person) -> Vec<Effect> {
    if choice == "discard" && asked.is_some_and(|asked| DISCARDING.contains(&asked)) {
        not_planned("Discarded", person, None)
    } else {
        Vec::new()
    }
}

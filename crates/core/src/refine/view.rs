use chrono::SecondsFormat;
use serde::Serialize;
use ts_rs::TS;

use super::refs::ref_label;
use crate::events::{AppEvent, EventType, Mark, RefineFrom, RefineKind, RefineStatus};
use crate::intake::StoredEvent;
use crate::limits::{js_number, js_trim};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TurnOwner {
    pub text: String,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RefineTurnView {
    pub id: i64,
    pub at: String,
    pub owner: TurnOwner,
    pub reply: String,
    pub refs: Vec<String>,
    pub status: RefineStatus,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct FailedTurnView {
    pub id: i64,
    pub at: String,
    pub from: RefineFrom,
    pub reason: String,
    pub unreachable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PinView {
    pub n: i64,
    pub attachment: i64,
    #[serde(serialize_with = "js_number")]
    pub x: f64,
    #[serde(serialize_with = "js_number")]
    pub y: f64,
    pub text: String,
}

/// The chat of the current Brief: turns, refinements that failed, open topics, marks, changes and pins.
#[derive(Debug, Clone, PartialEq, Default, Serialize, TS)]
#[ts(export)]
pub struct RefinementView {
    pub turns: Vec<RefineTurnView>,
    pub failed: Vec<FailedTurnView>,
    pub topics: Option<Vec<String>>,
    pub marks: Vec<Mark>,
    pub changes: Vec<String>,
    pub pins: Vec<PinView>,
}

/// A question of the owner, not an answer: an own answer that ends in a question mark.
pub fn is_question(from: &RefineFrom) -> bool {
    from.kind == RefineKind::Own && js_trim(&from.text).ends_with('?')
}

fn current(events: &[StoredEvent]) -> &[StoredEvent] {
    let restart = events.iter().rposition(|stored| {
        matches!(
            stored.event.kind(),
            EventType::BriefSubmitted | EventType::BriefChangesRequested
        )
    });
    restart.map_or(events, |at| &events[at + 1..])
}

/// The chip of a turn: its pin or the reference of the question it answers.
pub fn ref_chip_of(from: &RefineFrom) -> Option<String> {
    match &from.pin {
        Some(pin) => Some(format!("pin{}", pin.n)),
        None => from.reference.clone(),
    }
}

fn same_source(a: &RefineFrom, b: &RefineFrom) -> bool {
    match &a.pin {
        Some(pin) => b.pin.as_ref().is_some_and(|other| other.n == pin.n),
        None => a.decision_id == b.decision_id,
    }
}

fn unique(items: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::new();
    items.retain(|item| {
        let fresh = !seen.contains(item);
        if fresh {
            seen.push(item.clone());
        }
        fresh
    });
}

/// The refinement of the Brief since it was last submitted or sent back. A failed turn disappears when a later
/// turn answers the same source; marks and topics are those of the last turn.
pub fn refinement_of(all: &[StoredEvent]) -> RefinementView {
    let mut view = RefinementView::default();
    for stored in current(all) {
        let at = stored
            .created_at
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        match &stored.event {
            AppEvent::BriefRefineFailed {
                from,
                reason,
                unreachable,
            } => {
                remember_pin(&mut view.pins, from);
                view.failed.push(FailedTurnView {
                    id: stored.id,
                    at,
                    from: from.clone(),
                    reason: reason.clone(),
                    unreachable: *unreachable == Some(true),
                });
            }
            AppEvent::BriefRefined {
                from,
                reply,
                status,
                topics,
                refs,
                marks,
                changes,
                ..
            } => {
                remember_pin(&mut view.pins, from);
                if let Some(open) = view
                    .failed
                    .iter()
                    .position(|entry| same_source(&entry.from, from))
                {
                    view.failed.remove(open);
                }
                view.turns.push(RefineTurnView {
                    id: stored.id,
                    at,
                    owner: TurnOwner {
                        text: from.text.clone(),
                        reference: ref_chip_of(from),
                    },
                    reply: reply.clone(),
                    refs: refs.clone(),
                    status: *status,
                    changes: changes.clone(),
                });
                view.marks.clone_from(marks);
                view.topics = Some(topics.clone());
                view.changes.extend(changes.iter().cloned());
            }
            _ => {}
        }
    }
    unique(&mut view.changes);
    view
}

fn remember_pin(pins: &mut Vec<PinView>, from: &RefineFrom) {
    let Some(pin) = &from.pin else { return };
    let seen = PinView {
        n: pin.n,
        attachment: pin.attachment,
        x: pin.x,
        y: pin.y,
        text: from.text.clone(),
    };
    match pins.iter_mut().find(|known| known.n == pin.n) {
        Some(known) => *known = seen,
        None => pins.push(seen),
    }
}

/// The sentence over the change list: what was added, changed and removed since the first draft.
pub fn change_sentence(changes: &[String]) -> String {
    if changes.is_empty() {
        return "Nothing open. The Brief stands as drafted.".to_owned();
    }
    let count = |verb: &str| {
        changes
            .iter()
            .filter(|change| {
                change
                    .strip_prefix(verb)
                    .is_some_and(|rest| rest.starts_with(':'))
            })
            .count()
    };
    let parts: Vec<String> = [
        ("Added", "added"),
        ("Changed", "changed"),
        ("Removed", "removed"),
    ]
    .iter()
    .filter(|(verb, _)| count(verb) > 0)
    .map(|(verb, word)| format!("{} {word}", count(verb)))
    .collect();
    format!("Nothing open. Since the first draft: {}.", parts.join(", "))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chip {
    #[serde(rename = "ref")]
    pub reference: String,
    pub label: String,
}

pub fn chip_labels(refs: &[String]) -> Vec<Chip> {
    refs.iter()
        .map(|reference| Chip {
            reference: reference.clone(),
            label: ref_label(reference),
        })
        .collect()
}

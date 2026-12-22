//! The outcome of a Retro: what the owner agreed to, built, edited and checked before it is applied.

use std::collections::HashMap;

use super::changes::undecided_count;
use super::memory::{DOCUMENT_SCOPES, DocumentScope};
use super::schema::{
    Decision, Outcome, OutcomeChange, OutcomeDocument, OutcomeTicket, Proposal, RetroError,
    RetroState, invalid,
};
use crate::decisions::Person;
use crate::decisions::may_decide;
use crate::limits::js_trim;

pub const NOT_A_BAUHERR: &str = "Only a Bauherr of this Workspace holds a Retro.";
pub const NO_OUTCOME: &str = "This Retro has no outcome yet.";
pub const ALREADY_APPLIED: &str = "This Retro is already applied.";
pub const UNDECIDED: &str = "Keep or discard every change first.";
pub const NOT_AN_ADMIN: &str = "Only an Admin applies a change to the Factory document.";

/// Only a Bauherr of the Workspace holds a Retro.
pub fn guard(person: &Person, workspace: i64) -> Result<(), RetroError> {
    if may_decide(person, workspace) {
        Ok(())
    } else {
        Err(invalid(NOT_A_BAUHERR))
    }
}

fn document_of(
    scope: DocumentScope,
    base: &str,
    agreed: &[&Proposal],
    earlier: Option<&Outcome>,
) -> OutcomeDocument {
    let before = |id: &str| {
        earlier
            .into_iter()
            .flat_map(|outcome| &outcome.documents)
            .flat_map(|document| &document.changes)
            .find(|change| change.id == id)
    };
    let changes = agreed
        .iter()
        .filter(|proposal| proposal.level.as_str() == scope.as_str())
        .filter_map(|proposal| {
            let change = proposal.change.as_ref()?;
            Some(
                before(&proposal.id)
                    .cloned()
                    .unwrap_or_else(|| OutcomeChange {
                        id: proposal.id.clone(),
                        title: proposal.title.clone(),
                        section: change.section,
                        remove: change.remove.clone(),
                        add: change.add.clone(),
                        decision: Decision::Undecided,
                    }),
            )
        })
        .collect();
    OutcomeDocument {
        scope,
        base: base.to_owned(),
        changes,
    }
}

/// The outcome of the agreed proposals; an applied Retro is refused. `bases` holds the current text of the three documents in
/// the order of `DOCUMENT_SCOPES`; an earlier outcome keeps its decisions, edits and ticket numbers.
#[allow(clippy::implicit_hasher)]
pub fn build_outcome(
    state: RetroState,
    agreed: &[String],
    known: &HashMap<String, Proposal>,
    bases: &[String; 3],
    earlier: Option<&Outcome>,
) -> Result<Outcome, RetroError> {
    if state == RetroState::Applied {
        return Err(invalid(ALREADY_APPLIED));
    }
    let proposals: Vec<&Proposal> = agreed.iter().filter_map(|id| known.get(id)).collect();
    let documents = DOCUMENT_SCOPES
        .iter()
        .zip(bases)
        .map(|(scope, base)| document_of(*scope, base, &proposals, earlier))
        .collect();
    let before = |id: &str| {
        earlier
            .into_iter()
            .flat_map(|outcome| &outcome.tickets)
            .rev()
            .find(|ticket| ticket.id == id)
    };
    let tickets = proposals
        .iter()
        .filter_map(|proposal| {
            let ticket = proposal.ticket.as_ref()?;
            let earlier = before(&proposal.id);
            Some(OutcomeTicket {
                id: proposal.id.clone(),
                title: ticket.title.clone(),
                body: ticket.body.clone(),
                repo: ticket.repo,
                decision: earlier.map_or(Decision::Undecided, |ticket| ticket.decision),
                number: earlier.and_then(|ticket| ticket.number),
            })
        })
        .collect();
    Ok(Outcome {
        documents,
        tickets,
        saved: earlier
            .map(|outcome| outcome.saved.clone())
            .unwrap_or_default(),
    })
}

fn editable(state: RetroState, outcome: Option<&Outcome>) -> Result<&Outcome, RetroError> {
    let outcome = outcome.ok_or_else(|| RetroError::NotFound(NO_OUTCOME.to_owned()))?;
    if state == RetroState::Applied {
        return Err(invalid(ALREADY_APPLIED));
    }
    Ok(outcome)
}

/// The outcome after the owner kept or discarded one change.
pub fn decide_change(
    state: RetroState,
    outcome: Option<&Outcome>,
    id: &str,
    decision: Decision,
) -> Result<Outcome, RetroError> {
    let mut next = editable(state, outcome)?.clone();
    for change in next
        .documents
        .iter_mut()
        .flat_map(|document| &mut document.changes)
        .filter(|change| change.id == id)
    {
        change.decision = decision;
    }
    Ok(next)
}

/// The outcome after the owner rewrote the text of one change.
pub fn edit_change(
    state: RetroState,
    outcome: Option<&Outcome>,
    id: &str,
    add: &str,
) -> Result<Outcome, RetroError> {
    if js_trim(add).is_empty() {
        return Err(invalid("A change cannot be empty: discard it instead."));
    }
    let mut next = editable(state, outcome)?.clone();
    for change in next
        .documents
        .iter_mut()
        .flat_map(|document| &mut document.changes)
        .filter(|change| change.id == id)
    {
        js_trim(add).clone_into(&mut change.add);
    }
    Ok(next)
}

/// The outcome after the owner kept or discarded one ticket.
pub fn decide_ticket(
    state: RetroState,
    outcome: Option<&Outcome>,
    id: &str,
    decision: Decision,
) -> Result<Outcome, RetroError> {
    let mut next = editable(state, outcome)?.clone();
    for ticket in next.tickets.iter_mut().filter(|ticket| ticket.id == id) {
        ticket.decision = decision;
    }
    Ok(next)
}

/// Whether this person may apply the outcome: a Bauherr, and only an admin keeps a Factory change.
pub fn check_person(person: &Person, workspace: i64, outcome: &Outcome) -> Result<(), RetroError> {
    guard(person, workspace)?;
    let keeps_factory = outcome.documents.iter().any(|document| {
        document.scope == DocumentScope::Factory
            && document
                .changes
                .iter()
                .any(|change| change.decision == Decision::Keep)
    });
    if keeps_factory && person.role != "admin" {
        return Err(RetroError::NotAllowedToChangeMemory(
            NOT_AN_ADMIN.to_owned(),
        ));
    }
    Ok(())
}

/// What `apply` does first: nothing for an applied Retro, the outcome to work on otherwise.
pub fn ready_to_apply(
    state: RetroState,
    outcome: Option<&Outcome>,
) -> Result<Option<&Outcome>, RetroError> {
    let outcome = outcome.ok_or_else(|| RetroError::NotFound(NO_OUTCOME.to_owned()))?;
    Ok((state != RetroState::Applied).then_some(outcome))
}

/// Refuses an outcome with changes or tickets nobody has decided.
pub fn ensure_decided(outcome: &Outcome) -> Result<(), RetroError> {
    if undecided_count(outcome) > 0 {
        return Err(RetroError::Undecided(UNDECIDED.to_owned()));
    }
    Ok(())
}

/// The documents with at least one kept change, in scope order.
pub fn kept_documents(outcome: &Outcome) -> impl Iterator<Item = &OutcomeDocument> {
    outcome.documents.iter().filter(|document| {
        document
            .changes
            .iter()
            .any(|change| change.decision == Decision::Keep)
    })
}

/// The body of an issue a kept ticket opens, and its idempotency reference.
pub fn issue_of(ticket: &OutcomeTicket, retro: i64, created_day: &str) -> (String, String) {
    (
        format!("{}\n\nFrom the Retro of {created_day}.", ticket.body),
        format!("bauherr-retro-{retro}-{}", ticket.id),
    )
}

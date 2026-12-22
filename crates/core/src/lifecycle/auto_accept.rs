//! Accepting a Result without the owner, when every fact allows it.

use crate::events::AutoAccepted;
use crate::record::schema::{Door, RecordSource};
use crate::state::Checks;

pub const NEEDS_OWNER_LABEL: &str = "bauherr:needs-owner";
pub const AUTO_ACCEPT_ACTOR: &str = "auto-accept";
pub const SEND_BACK_DAYS: i64 = 30;
pub const DEFAULT_MAX_SEND_BACK: f64 = 10.0;

/// How the product's Tickets of the last `SEND_BACK_DAYS` days went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct History {
    pub done: i64,
    pub sent_back: i64,
}

/// `history` stays `None` until the cheap facts allow an acceptance at all.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoAcceptFacts {
    pub max_send_back: f64,
    pub door: Option<Door>,
    pub criteria_met: i64,
    pub criteria_total: i64,
    pub dropped: usize,
    pub overridden: bool,
    pub checks: Checks,
    pub required_checks: usize,
    pub outsider: bool,
    pub open_pictures: usize,
    pub needs_owner: bool,
    pub history: Option<History>,
}

pub fn is_outsider(source: &RecordSource) -> bool {
    source.external || source.alert.is_some()
}

fn early_blocker(facts: &AutoAcceptFacts) -> Option<String> {
    let said = |sentence: &str| Some(sentence.to_owned());
    if facts.outsider {
        return said("The ticket came from outside the team.");
    }
    if facts.door != Some(Door::TwoWay) {
        return said("The change cannot be undone.");
    }
    if facts.required_checks == 0 {
        return said("No required checks are configured.");
    }
    if facts.criteria_total == 0 || facts.criteria_met < facts.criteria_total || facts.overridden {
        return said("A criterion is not met.");
    }
    if facts.dropped > 0 {
        return said("A criterion was dropped.");
    }
    if facts.checks != Checks::Passed {
        return said("The checks are not green.");
    }
    if facts.open_pictures > 0 {
        return said("A before and after picture is missing.");
    }
    facts
        .needs_owner
        .then(|| format!("The ticket is labelled {NEEDS_OWNER_LABEL}."))
}

#[allow(clippy::cast_precision_loss)]
fn blocker_of(facts: &AutoAcceptFacts) -> Option<String> {
    let early = early_blocker(facts);
    let Some(history) = facts.history.filter(|_| early.is_none()) else {
        return early;
    };
    if history.done == 0 {
        return Some("No ticket was accepted in the last 30 days to judge by.".to_owned());
    }
    ((history.sent_back * 100) as f64 > facts.max_send_back * history.done as f64)
        .then(|| "Too many tickets were sent back.".to_owned())
}

pub fn is_early_blocked(facts: &AutoAcceptFacts) -> bool {
    early_blocker(facts).is_some()
}

/// The facts to record with the acceptance, or `None` when the owner must decide.
#[allow(clippy::cast_precision_loss)]
pub fn auto_accepted_of(facts: &AutoAcceptFacts) -> Option<AutoAccepted> {
    let history = facts.history.filter(|_| blocker_of(facts).is_none())?;
    Some(AutoAccepted {
        door: AutoAccepted::DOOR,
        criteria_met: facts.criteria_met,
        criteria_total: facts.criteria_total,
        checks: AutoAccepted::CHECKS,
        send_back_percent: if history.done == 0 {
            0.0
        } else {
            (history.sent_back * 100) as f64 / history.done as f64
        },
        max_send_back_percent: facts.max_send_back,
    })
}

/// What happens to a Result that is ready: the owner is asked, it is accepted, or it waits for its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultGate {
    Raise,
    Accepted,
    Parts { reason: String },
}

/// Open parts hold the Result back before anything else; `auto` is not looked at then, so the
/// caller may load it only when no part is open.
pub fn result_gate(open_parts: &[i64], auto: Option<&AutoAccepted>) -> ResultGate {
    if !open_parts.is_empty() {
        let named: Vec<String> = open_parts
            .iter()
            .map(|number| format!("#{number}"))
            .collect();
        return ResultGate::Parts {
            reason: format!("Waiting for parts {}", named.join(", ")),
        };
    }
    match auto {
        Some(_) => ResultGate::Accepted,
        None => ResultGate::Raise,
    }
}

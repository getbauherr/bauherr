//! What the owner is asked on a card and which answer is recommended.

use serde::Serialize;
use ts_rs::TS;

use crate::decisions::{
    AGENT_ASK, BACK_TO_BRIEF, DROP_CRITERIA, OWN_ANSWER, VERIFY_EXITS, choices,
};
use crate::lifecycle::{CardKind, can_go_back};
use crate::record::schema::{CriterionStatus, DroppedCriterion, TicketRecord};
use crate::state::{Card, State};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct CriterionRef {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DecisionView {
    pub ask: String,
    pub options: Vec<String>,
    pub recommended: Option<String>,
    pub suggested_criteria: Option<Vec<String>>,
    pub criteria: Vec<CriterionRef>,
    #[ts(type = "Array<{ id: string, text: string, note: string }>")]
    pub dropped: Vec<DroppedCriterion>,
}

fn ask_of(card: &Card) -> String {
    if card.card == CardKind::Question {
        format!("question:{}", card.reason)
    } else {
        card.card.to_string()
    }
}

fn options_of(ask: &str, card: &Card, state: &State) -> Vec<String> {
    if ask == AGENT_ASK {
        let mut options = card.options.clone();
        options.push(OWN_ANSWER.to_owned());
        if can_go_back(state) {
            options.push(BACK_TO_BRIEF.to_owned());
        }
        return options;
    }
    if card.options.is_empty() {
        choices(ask).into_iter().map(str::to_owned).collect()
    } else {
        card.options.clone()
    }
}

fn recommended_of(ask: &str, options: &[String], card: &Card) -> Option<String> {
    if let Some(suggested) = card
        .suggestion
        .as_ref()
        .map(|suggestion| suggestion.choice.as_str())
        && options.iter().any(|option| option == suggested)
    {
        return Some(suggested.to_owned());
    }
    let first = options.first()?;
    (ask != AGENT_ASK || VERIFY_EXITS.contains(&first.as_str())).then(|| first.clone())
}

/// The question, its options and the criteria it can drop, or `None` without an open card.
pub fn decision_of(
    card: Option<&Card>,
    record: &TicketRecord,
    state: &State,
) -> Option<DecisionView> {
    let card = card?;
    let ask = ask_of(card);
    let criteria: Vec<CriterionRef> = record
        .criteria
        .iter()
        .map(|criterion| CriterionRef {
            id: criterion.id.clone(),
            text: criterion.text.clone(),
        })
        .collect();
    let droppable = criteria.len() > 1;
    let options: Vec<String> = options_of(&ask, card, state)
        .into_iter()
        .filter(|option| droppable || option != DROP_CRITERIA)
        .collect();
    Some(DecisionView {
        recommended: recommended_of(&ask, &options, card),
        suggested_criteria: card
            .suggestion
            .as_ref()
            .and_then(|suggestion| suggestion.criteria.clone()),
        ask,
        options,
        criteria,
        dropped: record.dropped.clone(),
    })
}

/// The criteria an overridden verification accepted without them being met or waived.
pub fn unmet_accepted(record: &TicketRecord, state: &State) -> Vec<String> {
    if !state.overridden {
        return Vec::new();
    }
    record
        .criteria
        .iter()
        .filter(|criterion| {
            !matches!(
                criterion.status,
                CriterionStatus::Met | CriterionStatus::Waived
            )
        })
        .map(|criterion| criterion.id.clone())
        .collect()
}

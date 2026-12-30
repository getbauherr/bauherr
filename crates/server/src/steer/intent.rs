use std::collections::BTreeMap;

use bauherr_core::decisions::{DROP_CRITERIA, dropped_of, entry};
use serde::Serialize;
use ts_rs::TS;

use super::reply::{ANSWER, COMMENT_TO_AGENT, SteerReply};
use crate::views::ticket::TicketView;

/// The decision the owner asked for in the chat, ready for the page to take after a click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DecideIntent {
    pub record_id: i64,
    pub ask: String,
    pub seq: u32,
    pub choice: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub criteria: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub answers: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Answer { text: String },
    Refused { text: String },
    Comment { text: String, body: String },
    Decide { text: String, input: DecideIntent },
}

impl Intent {
    /// What is shown in the chat.
    pub fn text(&self) -> &str {
        match self {
            Self::Answer { text }
            | Self::Refused { text }
            | Self::Comment { text, .. }
            | Self::Decide { text, .. } => text,
        }
    }
}

const WORDS: [(&str, &str); 10] = [
    ("approve", "approve the Brief"),
    ("request-changes", "send the Brief back with your note"),
    ("discard", "discard it"),
    ("accept", "accept the result"),
    ("send-back", "send the result back with your note"),
    ("retry", "retry it"),
    ("retry-with-guidance", "retry it with your guidance"),
    ("one-more-round", "grant one more review round"),
    ("accept-anyway", "accept it anyway"),
    ("retry-brief", "write the Brief again"),
];

fn joined(say: &str, line: &str) -> String {
    if say.is_empty() {
        line.to_owned()
    } else {
        format!("{say}\n\n{line}")
    }
}

fn refused(reply: &SteerReply, number: i64, why: &str) -> Intent {
    Intent::Refused {
        text: joined(&reply.say, &format!("I cannot do that on #{number}: {why}")),
    }
}

fn open_answers(view: &TicketView) -> BTreeMap<String, String> {
    view.record
        .decisions
        .iter()
        .filter(|decision| decision.answer.is_none())
        .map(|decision| (decision.id.clone(), decision.recommended.clone()))
        .collect()
}

fn input_of(view: &TicketView, reply: &SteerReply, ask: &str, seq: u32) -> DecideIntent {
    let answers = (ask == "brief" && reply.tool == "approve")
        .then(|| open_answers(view))
        .filter(|answers| !answers.is_empty());
    DecideIntent {
        record_id: view.record_id,
        ask: ask.to_owned(),
        seq,
        choice: reply.tool.clone(),
        note: reply.note.clone().filter(|note| !note.is_empty()),
        criteria: (reply.tool == DROP_CRITERIA).then(|| reply.criteria.clone().unwrap_or_default()),
        answers,
    }
}

fn problem_of(view: &TicketView, reply: &SteerReply, input: &DecideIntent) -> Option<String> {
    let asked = view
        .decision
        .as_ref()
        .filter(|decision| decision.options.contains(&reply.tool));
    let Some(decision) = asked else {
        return Some(format!(
            "\"{}\" is not one of the options the ticket asks you now.",
            reply.tool
        ));
    };
    let needs_note = entry(&decision.ask, &reply.tool).is_some_and(|entry| entry.needs_note);
    if needs_note && input.note.is_none() {
        return Some(format!(
            "\"{}\" needs your words: say what it should say.",
            reply.tool
        ));
    }
    if reply.tool == DROP_CRITERIA {
        let criteria = input.criteria.as_deref().unwrap_or_default();
        return dropped_of(&input.choice, criteria, &view.record)
            .err()
            .map(|error| error.to_string());
    }
    None
}

fn action_of(input: &DecideIntent, number: i64) -> String {
    if input.choice == DROP_CRITERIA {
        let criteria = input.criteria.as_deref().unwrap_or_default().join(", ");
        return format!("drop {criteria} from #{number}, without a new Brief");
    }
    let words = WORDS
        .iter()
        .find(|(choice, _)| *choice == input.choice)
        .map_or(input.choice.as_str(), |(_, words)| words);
    format!("{words} on #{number}")
}

fn decide_intent(view: &TicketView, reply: &SteerReply) -> Intent {
    let Some((card, decision)) = view.card.as_ref().zip(view.decision.as_ref()) else {
        return refused(
            reply,
            view.number,
            &format!(
                "\"{}\" is not one of the options the ticket asks you now.",
                reply.tool
            ),
        );
    };
    let input = input_of(view, reply, &decision.ask, card.seq);
    if let Some(problem) = problem_of(view, reply, &input) {
        return refused(reply, view.number, &problem);
    }
    let line = format!("You asked me to {}.", action_of(&input, view.number));
    Intent::Decide {
        text: joined(&reply.say, &line),
        input,
    }
}

fn comment_intent(view: &TicketView, reply: &SteerReply) -> Intent {
    let Some(note) = reply.note.clone().filter(|note| !note.is_empty()) else {
        return refused(reply, view.number, "I need the words to pass on.");
    };
    let line = format!(
        "You asked me to pass this to the agent working on #{}: \"{note}\"",
        view.number
    );
    Intent::Comment {
        text: joined(&reply.say, &line),
        body: note,
    }
}

/// What the reply of the model means for this ticket. Nothing is written: a decision is only proposed.
pub fn intent_of(view: &TicketView, reply: &SteerReply) -> Intent {
    if reply.tool == ANSWER {
        let text = if reply.say.is_empty() {
            "I have nothing to add.".to_owned()
        } else {
            reply.say.clone()
        };
        return Intent::Answer { text };
    }
    if reply.tool == COMMENT_TO_AGENT {
        comment_intent(view, reply)
    } else {
        decide_intent(view, reply)
    }
}

//! The turns of the Retro conversation and the reading of the model's answer.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::schema::{Opening, Parts, Proposal, Reply, RetroError, invalid};
use crate::limits::read::words;

pub const OPEN_LINE: &str = "Open the Retro. The context as JSON follows.";
pub const RETRY_LINE: &str =
    "Answer again as the one JSON object described in your instructions, and nothing else.";

words! {
    pub enum TurnRole {
        User = "user",
        Assistant = "assistant",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: TurnRole,
    pub content: String,
}

words! {
    pub enum MessageRole {
        Assistant = "assistant",
        Owner = "owner",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub role: MessageRole,
    pub body: String,
    pub parts: Option<Parts>,
}

/// What the notes of one ticket say, as the opening turn carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketNote {
    pub record_id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Documents {
    pub factory: String,
    pub workspace: String,
    pub product: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetroContext {
    pub label: String,
    pub opening: Opening,
    pub notes: Vec<TicketNote>,
    pub documents: Documents,
    pub files: BTreeMap<String, String>,
}

pub fn opening_turn(context: &RetroContext) -> Result<ChatTurn, serde_json::Error> {
    Ok(ChatTurn {
        role: TurnRole::User,
        content: format!("{OPEN_LINE}\n{}", serde_json::to_string(context)?),
    })
}

/// The turns the model sees: the opening, then every message in order.
pub fn turns_of(
    context: &RetroContext,
    messages: &[Message],
) -> Result<Vec<ChatTurn>, serde_json::Error> {
    let mut turns = vec![opening_turn(context)?];
    turns.extend(messages.iter().map(|message| {
        match message.role {
            MessageRole::Owner => ChatTurn {
                role: TurnRole::User,
                content: message.body.clone(),
            },
            MessageRole::Assistant => ChatTurn {
                role: TurnRole::Assistant,
                content: message
                    .parts
                    .as_ref()
                    .map_or_else(|| message.body.clone(), |parts| parts.raw.clone()),
            },
        }
    }));
    Ok(turns)
}

/// The turns of the one retry after an answer that could not be read.
pub fn retry_turns(turns: &[ChatTurn], raw: &str) -> Vec<ChatTurn> {
    let mut again = turns.to_vec();
    again.push(ChatTurn {
        role: TurnRole::Assistant,
        content: raw.to_owned(),
    });
    again.push(ChatTurn {
        role: TurnRole::User,
        content: RETRY_LINE.to_owned(),
    });
    again
}

/// The reply in an answer: the text from the first `{` to the last `}`.
pub fn parse_reply(raw: &str) -> Result<Reply, RetroError> {
    let unreadable = || invalid("The factory answered in a form I could not read.");
    let (Some(start), Some(end)) = (raw.find('{'), raw.rfind('}')) else {
        return Err(unreadable());
    };
    let json = raw.get(start..=end).ok_or_else(unreadable)?;
    let value: Value = serde_json::from_str(json).map_err(|_| unreadable())?;
    if !value.is_object() {
        return Err(unreadable());
    }
    serde_json::from_value(value).map_err(|_| unreadable())
}

/// Every proposal made so far; a later message overrides an earlier one with the same id.
pub fn proposals_of(messages: &[Message]) -> HashMap<String, Proposal> {
    let mut latest = HashMap::new();
    for proposal in messages
        .iter()
        .filter_map(|message| message.parts.as_ref())
        .flat_map(|parts| &parts.proposals)
    {
        latest.insert(proposal.id.clone(), proposal.clone());
    }
    latest
}

/// The agreed points with `ids` added, in order and without repeats; `None` when that changes nothing.
pub fn with_agreed(agreed: &[String], ids: &[String]) -> Option<Vec<String>> {
    let mut next: Vec<String> = Vec::new();
    for id in agreed.iter().chain(ids) {
        if !next.contains(id) {
            next.push(id.clone());
        }
    }
    (next.len() != agreed.len()).then_some(next)
}

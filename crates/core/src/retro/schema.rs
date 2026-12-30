//! The shapes a Retro stores and the model answers with, read with the rules of the zod schemas.

use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize, Serializer};
use ts_rs::TS;

use super::memory::{DocumentScope, Section};
use crate::limits::read::words;
use crate::limits::{js_number, js_trim};

words! {
    pub enum Level {
        Product = "product",
        Workspace = "workspace",
        Factory = "factory",
        Ticket = "ticket",
    }
}

words! {
    pub enum Repo {
        Product = "product",
        Factory = "factory",
    }
}

words! {
    pub enum Decision {
        Undecided = "undecided",
        Keep = "keep",
        Discard = "discard",
    }
}

words! {
    pub enum Confidence {
        High = "high",
        Medium = "medium",
        Low = "low",
    }
}

words! {
    pub enum RetroState {
        Open = "open",
        Outcome = "outcome",
        Applied = "applied",
    }
}

/// The errors a Retro answers with; the message is what the owner reads.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RetroError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Undecided(String),
    #[error("{0}")]
    NotAllowedToChangeMemory(String),
}

pub(crate) fn invalid(message: &str) -> RetroError {
    RetroError::Invalid(message.to_owned())
}

fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let raw = String::deserialize(deserializer)?;
    let trimmed = js_trim(&raw);
    if trimmed.is_empty() {
        return Err(D::Error::custom(
            "Too small: expected string to have >=1 characters",
        ));
    }
    Ok(trimmed.to_owned())
}

fn texts<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    struct Text(#[serde(deserialize_with = "text")] String);
    let items = Vec::<Text>::deserialize(deserializer)?;
    Ok(items.into_iter().map(|Text(text)| text).collect())
}

fn whole<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<i64>, D::Error> {
    #[derive(Deserialize)]
    struct Whole(f64);
    #[allow(clippy::cast_possible_truncation)]
    Vec::<Whole>::deserialize(deserializer)?
        .into_iter()
        .map(|Whole(number)| {
            if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0 {
                Ok(number as i64)
            } else {
                Err(D::Error::custom(
                    "Invalid input: expected int, received number",
                ))
            }
        })
        .collect()
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn confidence_medium() -> Confidence {
    Confidence::Medium
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DocumentChange {
    pub section: Section,
    #[serde(default)]
    pub remove: Option<String>,
    #[serde(deserialize_with = "text")]
    pub add: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketProposal {
    #[serde(deserialize_with = "text")]
    pub title: String,
    #[serde(deserialize_with = "text")]
    pub body: String,
    pub repo: Repo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(try_from = "RawProposal")]
pub struct Proposal {
    pub id: String,
    pub level: Level,
    pub title: String,
    pub cause: String,
    pub evidence: Vec<i64>,
    pub confidence: Confidence,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub change: Option<DocumentChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ticket: Option<TicketProposal>,
}

#[derive(Deserialize)]
struct RawProposal {
    #[serde(deserialize_with = "text")]
    id: String,
    level: Level,
    #[serde(deserialize_with = "text")]
    title: String,
    #[serde(default)]
    cause: String,
    #[serde(default, deserialize_with = "whole")]
    evidence: Vec<i64>,
    #[serde(default = "confidence_medium")]
    confidence: Confidence,
    #[serde(default, deserialize_with = "present")]
    change: Option<DocumentChange>,
    #[serde(default, deserialize_with = "present")]
    ticket: Option<TicketProposal>,
}

impl TryFrom<RawProposal> for Proposal {
    type Error = &'static str;

    fn try_from(raw: RawProposal) -> Result<Self, Self::Error> {
        let carries = if raw.level == Level::Ticket {
            raw.ticket.is_some()
        } else {
            raw.change.is_some()
        };
        if !carries {
            return Err(
                "a ticket proposal carries a ticket and every other level a document change",
            );
        }
        Ok(Self {
            id: raw.id,
            level: raw.level,
            title: raw.title,
            cause: raw.cause,
            evidence: raw.evidence,
            confidence: raw.confidence,
            change: raw.change,
            ticket: raw.ticket,
        })
    }
}

/// What the model answers one turn with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    #[serde(deserialize_with = "text")]
    pub message: String,
    #[serde(default)]
    pub proposals: Vec<Proposal>,
    #[serde(default, deserialize_with = "texts")]
    pub agreed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OutcomeChange {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub title: String,
    pub section: Section,
    #[serde(default)]
    pub remove: Option<String>,
    #[serde(deserialize_with = "text")]
    pub add: String,
    pub decision: Decision,
}

impl OutcomeChange {
    pub fn change(&self) -> DocumentChange {
        DocumentChange {
            section: self.section,
            remove: self.remove.clone(),
            add: self.add.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OutcomeDocument {
    pub scope: DocumentScope,
    pub base: String,
    pub changes: Vec<OutcomeChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OutcomeTicket {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub title: String,
    #[serde(deserialize_with = "text")]
    pub body: String,
    pub repo: Repo,
    pub decision: Decision,
    pub number: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Outcome {
    pub documents: Vec<OutcomeDocument>,
    pub tickets: Vec<OutcomeTicket>,
    pub saved: Vec<DocumentScope>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "RetroCounts")]
pub struct Counts {
    pub accepted: i64,
    pub runs: i64,
    pub questions: i64,
}

#[allow(clippy::ref_option)]
fn number<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => js_number(value, serializer),
        None => serializer.serialize_none(),
    }
}

fn numbers<S: Serializer>(values: &[Option<f64>], serializer: S) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Number<'a>(#[serde(serialize_with = "number")] &'a Option<f64>);
    serializer.collect_seq(values.iter().map(Number))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct OpeningFigure {
    pub key: String,
    #[serde(serialize_with = "number")]
    pub value: Option<f64>,
    #[serde(serialize_with = "number")]
    pub previous: Option<f64>,
    #[serde(serialize_with = "numbers")]
    pub history: Vec<Option<f64>>,
    pub far_off: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct OpeningTicket {
    pub record_id: i64,
    pub title: String,
    pub verify_rounds: i64,
    pub send_backs: i64,
    pub failed_runs: i64,
    pub questions: i64,
    pub off: Vec<String>,
}

/// The figures and far-off tickets a Retro opens with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Opening {
    pub counts: Counts,
    pub figures: Vec<OpeningFigure>,
    pub tickets: Vec<OpeningTicket>,
}

/// What an assistant message stores next to its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parts {
    pub proposals: Vec<Proposal>,
    pub raw: String,
}

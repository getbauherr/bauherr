use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::RequestError;
use super::fields::{Fields, MAX_QUESTIONS_PER_ROUND, MAX_ROUNDS, field_keys, readiness};
use crate::limits::read::{Reader, Text};
use crate::record::schema::RecordType;

/// A question of the model with the answers it offers and the one it suggests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RequestQuestion {
    pub field: String,
    pub text: String,
    pub options: Vec<String>,
    pub suggested: String,
}

pub fn read_question(r: &mut Reader, value: Option<&Value>) -> Option<RequestQuestion> {
    let d = r.object(value)?;
    let field = r.field(d, "field", |r, v| r.text(v, Text::ID.max(40)));
    let text = r.field(d, "text", |r, v| r.text(v, Text::ID.max(200)));
    let options = r.field(d, "options", |r, v| {
        r.texts(v, 2, Some(4), Text::ID.max(80))
    });
    let suggested = r.field(d, "suggested", |r, v| r.text(v, Text::ID.max(80)));
    Some(RequestQuestion {
        field: field?,
        text: text?,
        options: options?,
        suggested: suggested?,
    })
}

/// The question every solution-shaped change request is asked first.
pub fn problem_question() -> RequestQuestion {
    RequestQuestion {
        field: "problem".to_owned(),
        text: "What are you trying to get done when you need this, and what is in the way today?"
            .to_owned(),
        options: vec![
            "A task takes too long by hand".to_owned(),
            "Something is missing for a customer".to_owned(),
            "Something else".to_owned(),
        ],
        suggested: "A task takes too long by hand".to_owned(),
    }
}

/// The questions of a round, or why the round is refused.
pub fn accept_round(rounds: i64, questions: &[RequestQuestion]) -> Result<(), RequestError> {
    if questions.is_empty() {
        return Ok(());
    }
    if rounds >= MAX_ROUNDS {
        return Err(RequestError::QuestionsRefused(format!(
            "The factory asked {MAX_ROUNDS} rounds already: it asks no third round."
        )));
    }
    if questions.len() > MAX_QUESTIONS_PER_ROUND {
        return Err(RequestError::QuestionsRefused(format!(
            "A round holds at most {MAX_QUESTIONS_PER_ROUND} questions, not {}.",
            questions.len()
        )));
    }
    match questions.iter().find(|q| !q.options.contains(&q.suggested)) {
        Some(bad) => Err(RequestError::QuestionsRefused(format!(
            "The question \"{}\" needs a suggested answer from its options.",
            bad.text
        ))),
        None => Ok(()),
    }
}

/// A change request is asked for its problem first, in the first round only.
pub fn problem_first(
    kind: RecordType,
    given: &Fields,
    rounds: i64,
    questions: Vec<RequestQuestion>,
) -> Vec<RequestQuestion> {
    let problem_missing = readiness(kind, given)
        .missing
        .iter()
        .any(|field| field.key == "problem");
    if kind != RecordType::Change || rounds > 0 || !problem_missing {
        return questions;
    }
    let (own, rest): (Vec<_>, Vec<_>) = questions.into_iter().partition(|q| q.field == "problem");
    let first = own.into_iter().next().unwrap_or_else(problem_question);
    std::iter::once(first)
        .chain(rest)
        .take(MAX_QUESTIONS_PER_ROUND)
        .collect()
}

/// The questions that ask for a field of the type that is still empty.
pub fn still_missing(
    kind: RecordType,
    given: &Fields,
    questions: &[RequestQuestion],
) -> Vec<RequestQuestion> {
    let keys = field_keys(kind);
    let missing = readiness(kind, given).missing;
    questions
        .iter()
        .filter(|q| {
            keys.contains(&q.field.as_str()) && missing.iter().any(|field| field.key == q.field)
        })
        .cloned()
        .collect()
}

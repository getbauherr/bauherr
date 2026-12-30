use serde_json::Value;

use super::view::PinView;
use crate::decisions::{DecisionError, OWN_ANSWER, OWN_ANSWER_MAX, Person, may_decide};
use crate::events::{RefineFrom, RefineKind, RefinePin};
use crate::lifecycle::CardKind;
use crate::limits::read::{Bound, Issue, Reader, Text};
use crate::record::schema::Decision;

/// The owner answers a question of the Brief with one of its options or with words of their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerInput {
    pub record_id: i64,
    pub decision_id: String,
    pub option: Option<String>,
    pub own: Option<String>,
    pub reference: Option<String>,
}

impl AnswerInput {
    pub fn parse(raw: &Value) -> Result<Self, Vec<Issue>> {
        let mut r = Reader::new();
        let read = |r: &mut Reader| {
            let d = r.object(Some(raw))?;
            let record_id = r.field(d, "recordId", |r, v| r.int(v, &[Bound::Above(0)]));
            let decision_id = r.field(d, "decisionId", |r, v| r.text(v, Text::FILLED));
            let option = r.field(d, "option", |r, v| {
                r.optional(v, |r, v| r.text(v, Text::FILLED))
            });
            let own = r.field(d, "own", |r, v| {
                r.optional(v, |r, v| r.text(v, Text::ID.max(OWN_ANSWER_MAX)))
            });
            let reference = r.field(d, "ref", |r, v| {
                r.optional(v, |r, v| r.text(v, Text::FILLED))
            });
            let sound = r.sound_since(0);
            let input = Self {
                record_id: record_id?,
                decision_id: decision_id?,
                option: option?,
                own: own?,
                reference: reference?,
            };
            if sound && input.option.is_some() == input.own.is_some() {
                r.issue("give an option or an own answer");
            }
            Some(input)
        };
        let input = read(&mut r);
        r.finish(input)
    }
}

/// The owner comments on a spot of the mockup.
#[derive(Debug, Clone, PartialEq)]
pub struct PinInput {
    pub record_id: i64,
    pub attachment: i64,
    pub x: f64,
    pub y: f64,
    pub text: String,
}

impl PinInput {
    pub fn parse(raw: &Value) -> Result<Self, Vec<Issue>> {
        let mut r = Reader::new();
        let read = |r: &mut Reader| {
            let d = r.object(Some(raw))?;
            let record_id = r.field(d, "recordId", |r, v| r.int(v, &[Bound::Above(0)]));
            let attachment = r.field(d, "attachment", |r, v| r.int(v, &[Bound::Above(0)]));
            let percent = &[Bound::Min(0), Bound::Max(100)];
            let x = r.field(d, "x", |r, v| r.number(v, percent));
            let y = r.field(d, "y", |r, v| r.number(v, percent));
            let text = r.field(d, "text", |r, v| r.text(v, Text::ID.max(OWN_ANSWER_MAX)));
            Some(Self {
                record_id: record_id?,
                attachment: attachment?,
                x: x?,
                y: y?,
                text: text?,
            })
        };
        let input = read(&mut r);
        r.finish(input)
    }
}

/// Only an owner of the workspace may answer, and only while the Ticket waits on a Brief decision.
pub fn assert_brief_open(
    person: &Person,
    workspace: i64,
    record_id: i64,
    card: Option<CardKind>,
) -> Result<(), DecisionError> {
    if !may_decide(person, workspace) {
        return Err(DecisionError::NotAllowedToDecide(format!(
            "Person {} may not decide on record {record_id}: ask a Bauherr of it.",
            person.id
        )));
    }
    if card != Some(CardKind::Brief) {
        return Err(DecisionError::InvalidDecision(
            "The ticket is not waiting on a Brief decision: reload the page.".to_owned(),
        ));
    }
    Ok(())
}

/// The open decision the input answers.
pub fn open_decision<'a>(
    decisions: &'a [Decision],
    input: &AnswerInput,
) -> Result<&'a Decision, DecisionError> {
    let decision = decisions
        .iter()
        .find(|candidate| candidate.id == input.decision_id)
        .filter(|candidate| candidate.answer.is_none())
        .ok_or_else(|| {
            DecisionError::InvalidDecision(format!(
                "{} is not an open question of this Brief: reload the page.",
                input.decision_id
            ))
        })?;
    if let Some(option) = &input.option
        && !decision
            .options
            .iter()
            .any(|candidate| candidate.id == *option)
    {
        return Err(DecisionError::InvalidDecision(format!(
            "{option} is not an option of {}: pick one of its options.",
            decision.id
        )));
    }
    Ok(decision)
}

/// What the model is told the owner said.
pub fn answer_from(decision: &Decision, input: &AnswerInput) -> RefineFrom {
    let label = |option: &String| {
        decision
            .options
            .iter()
            .find(|candidate| candidate.id == *option)
            .map_or_else(|| option.clone(), |found| found.label.clone())
    };
    let text = input.own.clone().unwrap_or_else(|| {
        input
            .option
            .as_ref()
            .map_or_else(|| OWN_ANSWER.to_owned(), label)
    });
    RefineFrom {
        kind: if input.own.is_some() {
            RefineKind::Own
        } else {
            RefineKind::Answer
        },
        text,
        decision_id: Some(decision.id.clone()),
        reference: input.reference.clone().or_else(|| decision.part.clone()),
        pin: None,
    }
}

/// A pin comment: only on the newest version of the mockup, numbered after the pins so far.
pub fn pin_from(
    input: &PinInput,
    latest_mockup: Option<i64>,
    pins: &[PinView],
) -> Result<RefineFrom, DecisionError> {
    if latest_mockup != Some(input.attachment) {
        return Err(DecisionError::InvalidDecision(
            "That mockup has a newer version: reload the page and comment on it.".to_owned(),
        ));
    }
    let n = pins.iter().map(|pin| pin.n).max().unwrap_or(0).max(0) + 1;
    Ok(RefineFrom {
        kind: RefineKind::Pin,
        text: input.text.clone(),
        decision_id: None,
        reference: None,
        pin: Some(RefinePin {
            n,
            attachment: input.attachment,
            x: input.x,
            y: input.y,
        }),
    })
}

/// The source of a failed refinement, to try it again.
pub fn retry_from(
    failed: &[super::view::FailedTurnView],
    failed_id: i64,
) -> Result<RefineFrom, DecisionError> {
    failed
        .iter()
        .find(|entry| entry.id == failed_id)
        .map(|entry| entry.from.clone())
        .ok_or_else(|| {
            DecisionError::InvalidDecision(
                "That refinement already went through: reload the page.".to_owned(),
            )
        })
}

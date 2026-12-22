use std::collections::BTreeMap;

use chrono::{DateTime, SecondsFormat, Utc};

use super::OWN_ANSWER;
use crate::limits::{js_trim, utf16_len};
use crate::record::schema::{DecidedBy, Decision, TicketRecord};

/// Decision id to the chosen option id, or to the owner's own words.
pub type Answers = BTreeMap<String, String>;

pub const OWN_ANSWER_MAX: usize = 300;

fn decision_problem(
    decision: &Decision,
    given: Option<&String>,
    text: Option<&str>,
) -> Option<String> {
    let id = &decision.id;
    match (given, text) {
        (Some(_), Some(_)) => Some(format!(
            "Decision {id} has an option and an own answer: give only one of them."
        )),
        (_, Some(text)) => (text.is_empty() || utf16_len(text) > OWN_ANSWER_MAX).then(|| {
            format!("The own answer of {id} must have 1 to {OWN_ANSWER_MAX} characters: fix it.")
        }),
        (None, None) => Some(format!(
            "Decision {id} is open: answer it with one of its options."
        )),
        (Some(given), None) => (!decision.options.iter().any(|option| option.id == *given))
            .then(|| format!("{given} is not an option of {id}: pick one of its options.")),
    }
}

/// Why the answers do not settle the open decisions of the Brief, or `None` when they do.
pub fn answers_problem(record: &TicketRecord, answers: &Answers, own: &Answers) -> Option<String> {
    let open: Vec<&Decision> = record
        .decisions
        .iter()
        .filter(|decision| decision.answer.is_none())
        .collect();
    let unknown: Vec<&str> = answers
        .keys()
        .chain(own.keys())
        .filter(|id| !open.iter().any(|decision| decision.id == **id))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        let ids = unknown.join(", ");
        return Some(format!(
            "{ids} is not an open decision of this Brief: answer only its open decisions."
        ));
    }
    open.into_iter().find_map(|decision| {
        decision_problem(
            decision,
            answers.get(&decision.id),
            own.get(&decision.id).map(|text| js_trim(text)),
        )
    })
}

/// The decisions of the record with the owner's answers stamped on.
pub fn with_answers(
    record: &TicketRecord,
    answers: &Answers,
    own: &Answers,
    now: DateTime<Utc>,
) -> Vec<Decision> {
    let at = now.to_rfc3339_opts(SecondsFormat::Millis, true);
    let stamped = |decision: &Decision, answer: &str, text: Option<&str>| Decision {
        answer: Some(answer.to_owned()),
        text: text.map(str::to_owned).or_else(|| decision.text.clone()),
        by: Some(DecidedBy::Owner),
        at: Some(at.clone()),
        ..decision.clone()
    };
    let answered = |decision: &Decision| match (own.get(&decision.id), answers.get(&decision.id)) {
        (Some(text), _) => stamped(decision, OWN_ANSWER, Some(js_trim(text))),
        (None, Some(given)) => stamped(decision, given, None),
        (None, None) => decision.clone(),
    };
    record.decisions.iter().map(answered).collect()
}

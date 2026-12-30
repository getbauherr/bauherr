use std::collections::BTreeMap;

use serde::Serialize;

use crate::limits::js_trim;
use crate::record::schema::RecordType;

pub const MAX_QUESTIONS_PER_ROUND: usize = 3;
pub const MAX_ROUNDS: i64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FieldSpec {
    pub key: &'static str,
    pub label: &'static str,
}

const fn spec(key: &'static str, label: &'static str) -> FieldSpec {
    FieldSpec { key, label }
}

/// The fields a request of each type needs, in the order they are listed.
pub const FIELDS: [(RecordType, &[FieldSpec]); 4] = [
    (
        RecordType::Bug,
        &[
            spec("happened", "What happened"),
            spec("expected", "What was expected"),
            spec("steps", "Steps to reproduce"),
            spec("where", "Where"),
            spec("frequency", "How often"),
        ],
    ),
    (
        RecordType::Change,
        &[
            spec("who", "Who needs it"),
            spec(
                "problem",
                "What they are trying to get done, and what is in the way",
            ),
            spec("acceptance", "How they will know it works"),
        ],
    ),
    (RecordType::Question, &[spec("question", "The question")]),
    (
        RecordType::Chore,
        &[spec("what", "What exactly"), spec("where", "Where")],
    ),
];

/// What the owner has said so far, by field key.
pub type Fields = BTreeMap<String, String>;

pub fn fields(kind: RecordType) -> &'static [FieldSpec] {
    FIELDS
        .iter()
        .find(|(known, _)| *known == kind)
        .map_or(&[], |(_, list)| list)
}

pub fn field_keys(kind: RecordType) -> Vec<&'static str> {
    fields(kind).iter().map(|field| field.key).collect()
}

pub const fn type_word(kind: RecordType) -> &'static str {
    match kind {
        RecordType::Bug => "Something is broken (bug)",
        RecordType::Change => "Something new or different (change)",
        RecordType::Question => "A question",
        RecordType::Chore => "A routine request",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Readiness {
    pub complete: bool,
    pub missing: Vec<FieldSpec>,
}

/// Whether every field of the type has an answer.
pub fn readiness(kind: RecordType, given: &Fields) -> Readiness {
    let missing: Vec<FieldSpec> = fields(kind)
        .iter()
        .filter(|field| js_trim(given.get(field.key).map_or("", String::as_str)).is_empty())
        .copied()
        .collect();
    Readiness {
        complete: missing.is_empty(),
        missing,
    }
}

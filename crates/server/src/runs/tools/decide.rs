use bauherr_core::decisions::{Answers, Person};
use bauherr_core::limits::read::{Bound, Reader, Text};
use bauherr_core::limits::{NOTE_MAX, text_len};
use serde_json::Value;

use super::input::{optional_text, positive, read, text};
use super::{Deps, Result, Status};
use crate::engine::Decision;

const WORD: Text = Text::FILLED.max(100);

fn kind_of(value: Option<&Value>) -> &'static str {
    match value {
        Some(Value::Array(_)) => "array",
        Some(Value::String(_)) => "string",
        Some(Value::Number(_)) => "number",
        Some(Value::Bool(_)) => "boolean",
        _ => "null",
    }
}

fn answers(r: &mut Reader, value: Option<&Value>) -> Option<Answers> {
    let Some(Value::Object(fields)) = value else {
        r.expected(&format!("record, received {}", kind_of(value)));
        return None;
    };
    let read: Vec<Option<(String, String)>> = fields
        .iter()
        .map(|(key, answer)| {
            r.at(key, |r| {
                if !(1..=100).contains(&text_len(key)) {
                    r.issue("Invalid key in record");
                    return None;
                }
                Some((key.clone(), r.text(Some(answer), WORD)?))
            })
        })
        .collect();
    read.into_iter().collect()
}

/// Records the owner's decision on the card the Ticket shows.
pub(super) async fn run(deps: &Deps<'_>, person: &Person, raw: &Value) -> Result<Status> {
    const KEYS: [&str; 7] = [
        "record", "ask", "choice", "seq", "answers", "criteria", "note",
    ];
    let (record, decision) = read(raw, &KEYS, |r, d| {
        let record = positive(r, d, "record");
        let ask = text(r, d, "ask", WORD);
        let choice = text(r, d, "choice", WORD);
        let seq = r.field(d, "seq", |r, v| r.int(v, &[Bound::Min(0)]));
        let answers = r.field(d, "answers", |r, v| r.optional(v, answers));
        let criteria = r.field(d, "criteria", |r, v| {
            r.optional(v, |r, v| r.texts(v, 0, Some(7), Text::FILLED.max(20)))
        });
        let note = optional_text(r, d, "note", Text::ANY.max(NOTE_MAX * 2));
        let decision = Decision {
            ask: ask?,
            choice: choice?,
            seq: u32::try_from(seq?).unwrap_or(u32::MAX),
            note: note?,
            answers: answers?,
            criteria: criteria?.unwrap_or_default(),
            ..Decision::default()
        };
        Some((record?, decision))
    })?;
    deps.engine.decide(record, person, &decision).await?;
    Ok(Status::of("decided"))
}

use super::RequestError;
use super::draft::{DraftData, Similar};
use super::fields::{Fields, MAX_ROUNDS, field_keys, readiness};
use super::questions::{accept_round, problem_first, still_missing};
use super::reply::{ModelReply, context_of};
use crate::limits::js_trim;
use crate::record::schema::RecordType;

pub const OUT_OF_QUESTIONS: &str = " I have asked all the rounds I may: the card on the right lists what is still missing, and you can add it in your own words.";

/// The refusal of a message in a draft that is no longer open.
pub const CLOSED_TURN: &str = "This request is closed: start a new one.";

/// The system prompt of a turn: the skill, then the draft as it stands.
pub fn system_of(skill: &str, data: &DraftData) -> String {
    format!("{skill}\n\n## The draft now\n\n{}", context_of(data))
}

/// A reply and whether its questions were dropped because the rounds are used up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub reply: ModelReply,
    pub refused: bool,
}

/// One message of the chat as the model reads it: files named after the text.
pub fn turn_content(text: &str, file_names: &[String]) -> String {
    if file_names.is_empty() {
        text.to_owned()
    } else {
        format!("{text}\n[attached: {}]", file_names.join(", "))
    }
}

/// Whether the first turn should offer to join a similar open request before the model is asked.
pub const fn offers_similar(data: &DraftData) -> bool {
    !data.offered && data.rounds == 0
}

/// The draft after the offer was looked up: no questions, offered, with the similar request if any.
pub fn offer(data: &DraftData, similar: Option<Similar>) -> DraftData {
    DraftData {
        questions: Vec::new(),
        offered: true,
        offer: similar,
        ..data.clone()
    }
}

pub fn offer_text(similar: &Similar) -> String {
    format!(
        "This looks like the open request \"{}\" (#{}). Do you want to join it instead of sending a new request? Say what you need if it is different.",
        similar.title, similar.number
    )
}

/// Checks the questions of a reply against the rounds so far. With the rounds used up the questions are not an error:
/// the reply is taken and `refused` set.
pub fn checked(rounds: i64, reply: ModelReply) -> Result<Asked, RequestError> {
    if rounds >= MAX_ROUNDS && !reply.questions.is_empty() {
        return Ok(Asked {
            reply,
            refused: true,
        });
    }
    accept_round(rounds, &reply.questions)?;
    Ok(Asked {
        reply,
        refused: false,
    })
}

fn merged_fields(kind: RecordType, before: &Fields, reply: &ModelReply) -> Fields {
    let mut fields = before.clone();
    for key in field_keys(kind) {
        let value = reply.fields.get(key).map_or("", |value| js_trim(value));
        if !value.is_empty() {
            fields.insert(key.to_owned(), value.to_owned());
        }
    }
    fields
}

/// The draft after a reply and the message the chat shows: a confirmation when the type changed, the reply, and a
/// closing when the questions were refused and fields are still missing.
pub fn apply(data: &DraftData, reply: &ModelReply, refused: bool) -> (DraftData, String) {
    let kind = match data.kind {
        Some(known) if data.type_confirmed => known,
        _ => reply.kind,
    };
    let fields = merged_fields(kind, &data.fields, reply);
    let missing = still_missing(kind, &fields, &reply.questions);
    let asked = if refused {
        Vec::new()
    } else {
        problem_first(kind, &fields, data.rounds, missing)
    };
    let confirm = match &reply.confirm {
        Some(confirm) if data.kind != Some(kind) => format!("{confirm}\n\n"),
        _ => String::new(),
    };
    let closing = if refused && !readiness(kind, &fields).complete {
        OUT_OF_QUESTIONS
    } else {
        ""
    };
    let message = format!("{confirm}{}{closing}", reply.reply);
    let rounds = data.rounds + i64::from(!asked.is_empty());
    let answer = (kind == RecordType::Question)
        .then(|| reply.answer.clone().unwrap_or_else(|| reply.reply.clone()));
    let next = DraftData {
        kind: Some(kind),
        fields,
        questions: asked,
        rounds,
        title: if reply.title.is_empty() {
            data.title.clone()
        } else {
            reply.title.clone()
        },
        summary: if reply.summary.is_empty() {
            data.summary.clone()
        } else {
            reply.summary.clone()
        },
        answer,
        ..data.clone()
    };
    (next, message)
}

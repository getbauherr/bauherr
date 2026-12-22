use serde::Serialize;
use serde::ser::SerializeMap;
use serde_json::Value;

use super::RequestError;
use super::draft::DraftData;
use super::fields::{FIELDS, Fields, readiness};
use super::questions::{RequestQuestion, read_question};
use crate::limits::read::{Fields as Object, Issue, Reader, Text};
use crate::record::schema::RecordType;

pub const RETRY_LINE: &str = "Your last reply was not valid: answer with one JSON object only, at most 3 questions, each with options and one suggested option.";

/// What the model answers each turn of the request chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelReply {
    pub reply: String,
    #[serde(rename = "type")]
    pub kind: RecordType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    pub title: String,
    pub summary: String,
    pub fields: Fields,
    pub questions: Vec<RequestQuestion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

fn read_fields(r: &mut Reader, value: Option<&Value>) -> Option<Fields> {
    let d = r.object(value)?;
    let read: Vec<Option<(String, String)>> = d
        .iter()
        .map(|(key, item)| {
            r.at(key, |r| r.text(Some(item), Text::ANY))
                .map(|text| (key.clone(), text))
        })
        .collect();
    read.into_iter().collect()
}

fn read_reply(r: &mut Reader, d: &Object) -> Option<ModelReply> {
    let reply = r.field(d, "reply", |r, v| r.text(v, Text::ID.max(1500)));
    let kind = r.field(d, "type", |r, v| r.choice(v, RecordType::WORDS));
    let confirm = r.field(d, "confirm", |r, v| {
        r.optional(v, |r, v| r.text(v, Text::ID.max(200)))
    });
    let trimmed_max = |max| Text {
        trim: true,
        min: 0,
        max: Some(max),
    };
    let title = r.field(d, "title", |r, v| {
        r.optional(v, |r, v| r.text(v, trimmed_max(120)))
    });
    let summary = r.field(d, "summary", |r, v| {
        r.optional(v, |r, v| r.text(v, trimmed_max(400)))
    });
    let fields = r.field(d, "fields", |r, v| r.optional(v, read_fields));
    let questions = r.field(d, "questions", |r, v| {
        r.optional(v, |r, v| r.list(v, 0, None, read_question))
    });
    let answer = r.field(d, "answer", |r, v| {
        r.optional(v, |r, v| r.text(v, Text::ID.max(1500)))
    });
    Some(ModelReply {
        reply: reply?,
        kind: kind?,
        confirm: confirm?,
        title: title?.unwrap_or_default(),
        summary: summary?.unwrap_or_default(),
        fields: fields?.unwrap_or_default(),
        questions: questions?.unwrap_or_default(),
        answer: answer?,
    })
}

fn does_not_fit(issues: &[Issue]) -> RequestError {
    let first = issues.first().map_or_else(
        || "unknown".to_owned(),
        |issue| format!("{}: {}", issue.path_text(), issue.message),
    );
    RequestError::Invalid(format!("The model's reply does not fit: {first}"))
}

/// The JSON object between the first `{` and the last `}` of the model's answer, checked against the contract.
pub fn parse_reply(raw: &str) -> Result<ModelReply, RequestError> {
    let object = raw
        .find('{')
        .zip(raw.rfind('}'))
        .filter(|(start, end)| end >= start)
        .map(|(start, end)| &raw[start..=end])
        .ok_or_else(|| RequestError::Invalid("The model did not answer with JSON.".to_owned()))?;
    let json: Value = serde_json::from_str(object).map_err(|error| {
        RequestError::Invalid(format!("The model's reply does not fit: {error}"))
    })?;
    let mut r = Reader::new();
    let reply = r.object(Some(&json)).and_then(|d| read_reply(&mut r, d));
    r.finish(reply).map_err(|issues| does_not_fit(&issues))
}

struct InStoredOrder<'a>(&'a Fields);

impl Serialize for InStoredOrder<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut entries: Vec<(&String, &String)> = self.0.iter().collect();
        entries.sort_by_key(|(key, _)| (key.len(), key.as_str()));
        let mut map = serializer.serialize_map(Some(entries.len()))?;
        for (key, value) in entries {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

struct PerType;

impl Serialize for PerType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(FIELDS.len()))?;
        for (kind, list) in FIELDS {
            let keys: Vec<&str> = list.iter().map(|field| field.key).collect();
            map.serialize_entry(kind.as_str(), &keys)?;
        }
        map.end()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Context<'a> {
    #[serde(rename = "type")]
    kind: Option<RecordType>,
    type_confirmed: bool,
    rounds: i64,
    title: &'a str,
    fields: InStoredOrder<'a>,
    fields_per_type: PerType,
    missing: Vec<&'static str>,
}

/// The draft as the model sees it under `The draft now`; fields in the order the database stores them (shorter keys
/// first), as the TypeScript read them back.
pub fn context_of(data: &DraftData) -> String {
    let context = Context {
        kind: data.kind,
        type_confirmed: data.type_confirmed,
        rounds: data.rounds,
        title: &data.title,
        fields: InStoredOrder(&data.fields),
        fields_per_type: PerType,
        missing: data.kind.map_or_else(Vec::new, |kind| {
            readiness(kind, &data.fields)
                .missing
                .iter()
                .map(|field| field.key)
                .collect()
        }),
    };
    serde_json::to_string(&context).unwrap_or_default()
}

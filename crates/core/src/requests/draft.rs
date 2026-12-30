use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::fields::{FieldSpec, Fields, fields, readiness, type_word};
use super::questions::RequestQuestion;
use crate::limits::read::words;
use crate::record::schema::RecordType;

words! {
    pub enum DraftState {
        Open = "open",
        Sent = "sent",
        Joined = "joined",
        Closed = "closed",
    }
}

/// An open request of the product that a new one resembles, or one that was joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "SimilarRequest")]
pub struct Similar {
    pub number: i64,
    pub title: String,
    pub url: String,
}

/// What a request draft holds, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftData {
    #[serde(rename = "type")]
    pub kind: Option<RecordType>,
    pub type_confirmed: bool,
    pub title: String,
    pub summary: String,
    pub fields: Fields,
    pub rounds: i64,
    pub questions: Vec<RequestQuestion>,
    pub offered: bool,
    pub offer: Option<Similar>,
    pub joined: Option<Similar>,
    pub answer: Option<String>,
}

pub fn empty_draft() -> DraftData {
    DraftData {
        kind: None,
        type_confirmed: false,
        title: String::new(),
        summary: String::new(),
        fields: Fields::new(),
        rounds: 0,
        questions: Vec::new(),
        offered: false,
        offer: None,
        joined: None,
        answer: None,
    }
}

/// A file attached to the chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct DraftFile {
    pub id: i64,
    pub name: String,
    pub content_type: String,
    pub bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftField {
    pub key: &'static str,
    pub label: &'static str,
    pub value: String,
}

/// The draft as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct DraftView {
    pub state: DraftState,
    #[serde(rename = "type")]
    pub kind: Option<RecordType>,
    pub type_word: &'static str,
    pub title: String,
    pub fields: Vec<DraftField>,
    pub missing: Vec<&'static str>,
    pub complete: bool,
    pub questions: Vec<RequestQuestion>,
    pub files: Vec<DraftFile>,
    pub offer: Option<Similar>,
    pub joined: Option<Similar>,
    pub answer: Option<String>,
    pub issue_number: Option<i64>,
    pub rounds: i64,
}

pub fn draft_view(
    state: DraftState,
    data: &DraftData,
    files: Vec<DraftFile>,
    issue_number: Option<i64>,
) -> DraftView {
    let specs: &[FieldSpec] = data.kind.map_or(&[], fields);
    let ready = data.kind.map(|kind| readiness(kind, &data.fields));
    DraftView {
        state,
        kind: data.kind,
        type_word: data.kind.map_or("", type_word),
        title: data.title.clone(),
        fields: specs
            .iter()
            .map(|spec| DraftField {
                key: spec.key,
                label: spec.label,
                value: data.fields.get(spec.key).cloned().unwrap_or_default(),
            })
            .collect(),
        missing: ready
            .as_ref()
            .map(|ready| ready.missing.iter().map(|field| field.label).collect())
            .unwrap_or_default(),
        complete: ready.is_some_and(|ready| ready.complete),
        questions: data.questions.clone(),
        files,
        offer: data.offer.clone(),
        joined: data.joined.clone(),
        answer: data.answer.clone(),
        issue_number,
        rounds: data.rounds,
    }
}

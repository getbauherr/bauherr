use serde::Serialize;
use serde_json::Value;

use super::patch::{BriefPatch, read_patch};
use super::refs::REF_PATTERN;
use crate::events::{RefineStatus, is_ref};
use crate::limits::read::{Bound, Fields, Issue, Reader, Text};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NextOption {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The question the model asks next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NextQuestion {
    #[serde(rename = "ref")]
    pub reference: String,
    pub why: String,
    pub question: String,
    pub options: Vec<NextOption>,
    pub recommended: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefineOutput {
    pub reply: String,
    pub status: RefineStatus,
    pub topics: Vec<String>,
    pub patch: BriefPatch,
    pub refs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<NextQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct RefineOutputInvalid(pub String);

fn reference(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    r.matching(value, Text::ANY, is_ref, REF_PATTERN)
}

fn next_question(r: &mut Reader, value: Option<&Value>) -> Option<NextQuestion> {
    let d = r.object(value)?;
    let reference = r.field(d, "ref", reference);
    let why = r.field(d, "why", |r, v| r.text(v, Text::ID.max(300)));
    let question = r.field(d, "question", |r, v| r.text(v, Text::ID.max(200)));
    let options = r.field(d, "options", |r, v| {
        r.list(v, 2, Some(4), |r, v| {
            let d = r.object(v)?;
            let label = r.field(d, "label", |r, v| r.text(v, Text::ID.max(80)));
            let detail = r.field(d, "detail", |r, v| {
                r.optional(v, |r, v| r.text(v, Text::ID.max(300)))
            });
            Some(NextOption {
                label: label?,
                detail: detail?,
            })
        })
    });
    let recommended = r.field(d, "recommended", |r, v| {
        r.int(v, &[Bound::Min(1), Bound::Max(4)])
    });
    Some(NextQuestion {
        reference: reference?,
        why: why?,
        question: question?,
        options: options?,
        recommended: recommended?,
    })
}

fn read_output(r: &mut Reader, d: &Fields) -> Option<RefineOutput> {
    let reply = r.field(d, "reply", |r, v| r.text(v, Text::ID.max(500)));
    let status = r.field(d, "status", |r, v| r.choice(v, RefineStatus::WORDS));
    let topics = r.field(d, "topics", |r, v| {
        r.optional(v, |r, v| r.texts(v, 0, Some(8), Text::ID.max(60)))
    });
    let patch = r.field(d, "patch", |r, v| {
        r.optional(v, |r, v| {
            let d = r.object(v)?;
            read_patch(r, d)
        })
    });
    let refs = r.field(d, "refs", |r, v| {
        r.optional(v, |r, v| r.list(v, 0, Some(6), reference))
    });
    let next = r.field(d, "next", |r, v| r.optional(v, next_question));
    let sound = r.sound_since(0);
    let out = RefineOutput {
        reply: reply?,
        status: status?,
        topics: topics?.unwrap_or_default(),
        patch: patch?.unwrap_or_default(),
        refs: refs?.unwrap_or_default(),
        next: next?,
    };
    if sound {
        let asking = out.status == RefineStatus::Ask;
        if asking && out.next.is_none() {
            r.issue_at(&["next"], "status ask needs the next question");
        }
        if !asking && out.next.is_some() {
            r.issue_at(&["next"], "only status ask has a next question");
        }
        if let Some(next) = &out.next
            && i64::try_from(next.options.len()).is_ok_and(|len| next.recommended > len)
        {
            r.issue_at(&["next", "recommended"], "must point at one of the options");
        }
        if out.status == RefineStatus::Rewrite && !out.patch.is_empty() {
            r.issue_at(&["patch"], "a rewrite carries no patch");
        }
    }
    Some(out)
}

fn invalid(issues: &[Issue]) -> RefineOutputInvalid {
    let first = issues.first();
    let place = first
        .map(Issue::path_text)
        .filter(|place| !place.is_empty())
        .unwrap_or_else(|| "(root)".to_owned());
    let message = first.map_or("undefined", |issue| issue.message.as_str());
    RefineOutputInvalid(format!("The model answer is invalid at {place}: {message}"))
}

/// The JSON object between the first `{` and the last `}` of the model's answer, checked against the contract.
pub fn parse_refine(raw: &str) -> Result<RefineOutput, RefineOutputInvalid> {
    let object = raw
        .find('{')
        .zip(raw.rfind('}'))
        .filter(|(start, end)| end >= start)
        .map(|(start, end)| &raw[start..=end])
        .ok_or_else(|| {
            RefineOutputInvalid("The model did not answer with a JSON object.".to_owned())
        })?;
    let json: Value = serde_json::from_str(object)
        .map_err(|_| RefineOutputInvalid("The model answer is not valid JSON.".to_owned()))?;
    let mut r = Reader::new();
    let out = r.object(Some(&json)).and_then(|d| read_output(&mut r, d));
    r.finish(out).map_err(|issues| invalid(&issues))
}

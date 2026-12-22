mod patch;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::limits::read::{Bound, Fields, Issue, Reader, Text, words};
use crate::record::schema::{
    DecisionOption, PREVIEW_MAX, ProposedRelation, RecordType, Risk, SHAPE_MAX, StateRow, VerifyBy,
    read_relation, read_risk, read_state_row, read_verify_by, text,
};

pub use patch::{
    BuildResult, Built, DoneElsewhere, ReviewResult, SelfCheck, VerifiedCriterion, VerifyResult,
    VerifyVerdict,
};
pub(super) use patch::{build, review, verify};

const POSITIVE: &[Bound] = &[Bound::Above(0)];

fn line(r: &mut Reader, d: &Fields, key: &str, rule: Text) -> Option<String> {
    r.field(d, key, |r, v| r.text(v, rule))
}

fn lines(r: &mut Reader, d: &Fields, key: &str, max: usize, rule: Text) -> Option<Vec<String>> {
    r.field(d, key, |r, v| r.texts(v, 0, Some(max), rule))
}

fn word<T: Copy>(r: &mut Reader, d: &Fields, key: &str, options: &[(&str, T)]) -> Option<T> {
    r.field(d, key, |r, v| r.choice(v, options))
}

fn or_default<T: Default>(
    r: &mut Reader,
    value: Option<&Value>,
    read: impl FnOnce(&mut Reader, Option<&Value>) -> Option<T>,
) -> Option<T> {
    if value.is_none() {
        Some(T::default())
    } else {
        read(r, value)
    }
}

fn whole<T>(
    raw: &Value,
    read: impl FnOnce(&mut Reader, &Fields) -> Option<T>,
) -> (Result<T, Vec<Issue>>, bool) {
    let mut reader = Reader::new();
    let value = reader
        .object(Some(raw))
        .and_then(|fields| read(&mut reader, fields));
    let sound = reader.sound_since(0);
    (reader.finish(value), sound)
}

words! {
    pub enum IntakeOutcome {
        Accepted = "accepted",
        NeedsInfo = "needs-info",
        Duplicate = "duplicate",
        NotPlanned = "not-planned",
        NotABug = "not-a-bug",
        Disputed = "disputed",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    pub suggested: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeResult {
    pub outcome: IntakeOutcome,
    #[serde(rename = "type")]
    pub kind: RecordType,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub questions: Option<Vec<Question>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicate_of: Option<i64>,
}

pub(super) fn intake(raw: &Value) -> Result<IntakeResult, Vec<Issue>> {
    let read = |r: &mut Reader, d: &Fields| {
        let outcome = word(r, d, "outcome", IntakeOutcome::WORDS);
        let kind = word(r, d, "type", RecordType::WORDS);
        let reason = line(r, d, "reason", text(300));
        let question = |r: &mut Reader, v: Option<&Value>| {
            let d = r.object(v)?;
            let (asked, suggested) = (
                line(r, d, "text", text(200)),
                line(r, d, "suggested", text(200)),
            );
            Some(Question {
                text: asked?,
                suggested: suggested?,
            })
        };
        let questions = r.field(d, "questions", |r, v| {
            r.optional(v, |r, v| r.list(v, 1, Some(5), question))
        });
        let duplicate_of = r.field(d, "duplicateOf", |r, v| {
            r.optional(v, |r, v| r.int(v, POSITIVE))
        });
        let sound = r.sound_since(0);
        let result = IntakeResult {
            outcome: outcome?,
            kind: kind?,
            reason: reason?,
            questions: questions?,
            duplicate_of: duplicate_of?,
        };
        if sound && (result.outcome == IntakeOutcome::NeedsInfo) != result.questions.is_some() {
            r.issue_at(
                &["questions"],
                "give 1 to 5 questions exactly for needs-info",
            );
        }
        if sound && (result.outcome == IntakeOutcome::Duplicate) != result.duplicate_of.is_some() {
            r.issue_at(
                &["duplicateOf"],
                "give the issue number exactly for duplicate",
            );
        }
        Some(result)
    };
    whole(raw, read).0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefCriterion {
    pub text: String,
    pub verify: VerifyBy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefDecision {
    pub question: String,
    pub options: Vec<DecisionOption>,
    pub recommended: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BriefResult {
    pub goal: String,
    pub criteria: Vec<BriefCriterion>,
    pub constraints: Vec<String>,
    pub out_of_scope: Vec<String>,
    pub visible: bool,
    pub risk: Risk,
    pub decisions: Vec<BriefDecision>,
    pub plan: Vec<String>,
    pub relations: Vec<ProposedRelation>,
    pub shape: String,
    pub flow: String,
    pub state_table: Vec<StateRow>,
}

fn brief_criterion(r: &mut Reader, value: Option<&Value>) -> Option<BriefCriterion> {
    let d = r.object(value)?;
    let (wording, verify) = (
        line(r, d, "text", text(160)),
        r.field(d, "verify", read_verify_by),
    );
    r.strict(d, &["text", "verify"]);
    Some(BriefCriterion {
        text: wording?,
        verify: verify?,
    })
}

fn brief_decision(r: &mut Reader, value: Option<&Value>) -> Option<BriefDecision> {
    let option = |r: &mut Reader, v: Option<&Value>| {
        let d = r.object(v)?;
        let (id, label) = (line(r, d, "id", text(40)), line(r, d, "label", text(80)));
        let preview = r.field(d, "preview", |r, v| {
            r.optional(v, |r, v| r.text(v, text(PREVIEW_MAX)))
        });
        Some(DecisionOption {
            id: id?,
            label: label?,
            preview: preview?,
        })
    };
    let d = r.object(value)?;
    let question = line(r, d, "question", text(200));
    let options = r.field(d, "options", |r, v| r.list(v, 2, Some(4), option));
    let recommended = line(r, d, "recommended", text(40));
    Some(BriefDecision {
        question: question?,
        options: options?,
        recommended: recommended?,
    })
}

pub(super) fn brief(raw: &Value) -> Result<BriefResult, Vec<Issue>> {
    let shape = Text {
        trim: true,
        min: 0,
        max: Some(SHAPE_MAX),
    };
    let read = |r: &mut Reader, d: &Fields| {
        let goal = line(r, d, "goal", text(300));
        let criteria = r.field(d, "criteria", |r, v| r.list(v, 3, Some(7), brief_criterion));
        let constraints = r.field(d, "constraints", |r, v| {
            or_default(r, v, |r, v| r.texts(v, 0, Some(7), text(200)))
        });
        let out_of_scope = lines(r, d, "outOfScope", 5, text(160));
        let visible = r.field(d, "visible", Reader::boolean);
        let risk = r.field(d, "risk", read_risk);
        let decisions = r.field(d, "decisions", |r, v| {
            r.list(v, 0, Some(12), brief_decision)
        });
        let plan = lines(r, d, "plan", 7, text(160));
        let relations = r.field(d, "relations", |r, v| {
            or_default(r, v, |r, v| r.list(v, 0, Some(5), read_relation))
        });
        let drawn = r.field(d, "shape", |r, v| or_default(r, v, |r, v| r.text(v, shape)));
        let flow = r.field(d, "flow", |r, v| or_default(r, v, |r, v| r.text(v, shape)));
        let state_table = r.field(d, "stateTable", |r, v| {
            or_default(r, v, |r, v| r.list(v, 0, Some(28), read_state_row))
        });
        Some(BriefResult {
            goal: goal?,
            criteria: criteria?,
            constraints: constraints?,
            out_of_scope: out_of_scope?,
            visible: visible?,
            risk: risk?,
            decisions: decisions?,
            plan: plan?,
            relations: relations?,
            shape: drawn?,
            flow: flow?,
            state_table: state_table?,
        })
    };
    whole(raw, read).0
}

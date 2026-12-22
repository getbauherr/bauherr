use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use super::parts::{
    criterion, decision, dropped, line, lines, option, or_default, read_finding, read_relation,
    read_risk, read_state_row, read_verify_by, result, source, text, up_to,
};
use super::{
    Criterion, Decision, DecisionOption, DroppedCriterion, Finding, Plan, ProposedRelation,
    RecordSource, RecordType, ResultSummary, Risk, SHAPE_MAX, StateRow, TicketRecord, VerifyBy,
    describe_issue,
};
use crate::limits::read::{Issue, Reader};

fn kind(r: &mut Reader, value: Option<&Value>) -> Option<RecordType> {
    if value.and_then(Value::as_str) == Some("feature") {
        return Some(RecordType::Change);
    }
    r.choice(value, RecordType::WORDS)
}

fn unique_ids<'a>(r: &mut Reader, field: &str, ids: impl Iterator<Item = &'a String>) {
    let mut seen = HashSet::new();
    for (index, id) in ids.enumerate() {
        if !seen.insert(id) {
            r.issue_at(
                &[field, &index.to_string(), "id"],
                format!("duplicate id {id}"),
            );
        }
    }
}

fn record(r: &mut Reader, value: Option<&Value>) -> Option<TicketRecord> {
    let d = r.object(value)?;
    let v = r.field(d, "v", |r, v| {
        if v.and_then(Value::as_f64) == Some(1.0) {
            return Some(1);
        }
        r.expected("1");
        None
    });
    let goal = line(r, d, "goal", up_to(300));
    let kind = r.field(d, "type", kind);
    let source = r.field(d, "source", source);
    let criteria = r.field(d, "criteria", |r, v| r.list(v, 0, Some(7), criterion));
    let dropped = r.field(d, "dropped", |r, v| {
        or_default(r, v, |r, v| r.list(v, 0, Some(7), dropped))
    });
    let constraints = r.field(d, "constraints", |r, v| {
        or_default(r, v, |r, v| r.texts(v, 0, Some(7), text(200)))
    });
    let out_of_scope = lines(r, d, "outOfScope", 5, text(160));
    let visible = r.field(d, "visible", |r, v| or_default(r, v, Reader::boolean));
    let risk = r.field(d, "risk", |r, v| r.nullable(v, read_risk));
    let decisions = r.field(d, "decisions", |r, v| r.list(v, 0, Some(12), decision));
    let plan = r.field(d, "plan", |r, v| {
        let d = r.object(v)?;
        Some(Plan {
            steps: lines(r, d, "steps", 7, text(160))?,
        })
    });
    let relations = r.field(d, "relations", |r, v| {
        or_default(r, v, |r, v| r.list(v, 0, Some(5), read_relation))
    });
    let shape = r.field(d, "shape", |r, v| {
        or_default(r, v, |r, v| r.text(v, up_to(SHAPE_MAX)))
    });
    let flow = r.field(d, "flow", |r, v| {
        or_default(r, v, |r, v| r.text(v, up_to(SHAPE_MAX)))
    });
    let state_table = r.field(d, "stateTable", |r, v| {
        or_default(r, v, |r, v| r.list(v, 0, Some(28), read_state_row))
    });
    let findings = r.field(d, "findings", |r, v| r.list(v, 0, Some(20), read_finding));
    let handoff = line(r, d, "handoff", up_to(1200));
    let result = r.field(d, "result", |r, v| r.nullable(v, result));
    Some(TicketRecord {
        v: v?,
        goal: goal?,
        kind: kind?,
        source: source?,
        criteria: criteria?,
        dropped: dropped?,
        constraints: constraints?,
        out_of_scope: out_of_scope?,
        visible: visible?,
        risk: risk?,
        decisions: decisions?,
        plan: plan?,
        relations: relations?,
        shape: shape?,
        flow: flow?,
        state_table: state_table?,
        findings: findings?,
        handoff: handoff?,
        result: result?,
    })
}

fn read(value: &Value, ready: bool) -> Result<TicketRecord, Vec<Issue>> {
    let mut reader = Reader::new();
    let read = record(&mut reader, Some(value));
    if let Some(record) = read.as_ref().filter(|_| reader.sound_since(0)) {
        unique_ids(
            &mut reader,
            "criteria",
            record.criteria.iter().map(|criterion| &criterion.id),
        );
        unique_ids(
            &mut reader,
            "decisions",
            record.decisions.iter().map(|decision| &decision.id),
        );
        unique_ids(
            &mut reader,
            "findings",
            record.findings.iter().map(|finding| &finding.id),
        );
        if ready && record.goal.is_empty() {
            reader.issue_at(&["goal"], "the goal is not written");
        }
        if ready && record.criteria.len() < 3 {
            reader.issue_at(&["criteria"], "needs at least 3 criteria");
        }
        if ready && record.risk.is_none() {
            reader.issue_at(&["risk"], "the risk is not assessed");
        }
    }
    reader.finish(read)
}

/// Reads a stored record: unknown keys are dropped, texts trimmed, every limit and id rule holds.
pub fn parse_record(value: &Value) -> Result<TicketRecord, Vec<Issue>> {
    read(value, false)
}

/// A record whose Brief can be shown: also a goal, three criteria and a risk.
pub fn brief_ready(value: &Value) -> Result<TicketRecord, Vec<Issue>> {
    read(value, true)
}

impl<'de> Deserialize<'de> for TicketRecord {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = Value::deserialize(deserializer)?;
        parse_record(&stored).map_err(|issues| serde::de::Error::custom(describe_issue(&issues)))
    }
}

/// Deserializing a part of the record runs the same checks as reading the whole record.
macro_rules! checked_parts {
    ($($part:ty => $read:path),+ $(,)?) => {$(
        impl<'de> Deserialize<'de> for $part {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let stored = Value::deserialize(deserializer)?;
                let mut reader = Reader::new();
                let read = $read(&mut reader, Some(&stored));
                reader
                    .finish(read)
                    .map_err(|issues| serde::de::Error::custom(describe_issue(&issues)))
            }
        }
    )+};
}

checked_parts! {
    RecordSource => source,
    VerifyBy => read_verify_by,
    Criterion => criterion,
    DroppedCriterion => dropped,
    Risk => read_risk,
    ProposedRelation => read_relation,
    DecisionOption => option,
    Decision => decision,
    Finding => read_finding,
    StateRow => read_state_row,
    ResultSummary => result,
}

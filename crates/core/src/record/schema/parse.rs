use std::collections::HashSet;

use serde_json::Value;

use super::{
    Adopted, Axis, Change, ChangeTag, Cost, Criterion, CriterionStatus, DecidedBy, Decision,
    DecisionOption, Door, DroppedCriterion, Evidence, EvidenceKind, Finding, FindingStatus,
    OUTLINE_MAX, PREVIEW_MAX, Plan, ProposedRelation, RecordSource, RecordType, RelationKind,
    ResultSummary, Risk, SHAPE_MAX, SourceForge, StateOutcome, StateRow, TicketRecord, VerifyBy,
    VerifyKind,
};
use crate::decisions::OWN_ANSWER;
use crate::events::CommentRole;
use crate::limits::read::{Bound, Fields, Issue, Reader, Text, is_numbered};

const REPORTER_ROLES: &[(&str, CommentRole)] = &[
    ("bauherr", CommentRole::Bauherr),
    ("product-owner", CommentRole::ProductOwner),
];
const POSITIVE: &[Bound] = &[Bound::Above(0)];
const COUNT: &[Bound] = &[Bound::Min(0)];

/// A trimmed text of 1 to `max` characters.
pub const fn text(max: usize) -> Text {
    Text::ID.max(max)
}

const fn up_to(max: usize) -> Text {
    Text {
        trim: true,
        min: 0,
        max: Some(max),
    }
}

fn word<T: Copy>(r: &mut Reader, d: &Fields, key: &str, options: &[(&str, T)]) -> Option<T> {
    r.field(d, key, |r, v| r.choice(v, options))
}

fn line(r: &mut Reader, d: &Fields, key: &str, rule: Text) -> Option<String> {
    r.field(d, key, |r, v| r.text(v, rule))
}

#[allow(clippy::option_option)]
fn optional_line(r: &mut Reader, d: &Fields, key: &str, rule: Text) -> Option<Option<String>> {
    r.field(d, key, |r, v| r.optional(v, |r, v| r.text(v, rule)))
}

fn lines(r: &mut Reader, d: &Fields, key: &str, max: usize, rule: Text) -> Option<Vec<String>> {
    r.field(d, key, |r, v| r.texts(v, 0, Some(max), rule))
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

pub fn read_criterion_id(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    r.matching(
        value,
        Text::ANY,
        |id| is_numbered(id, "c"),
        "/^c[1-9][0-9]*$/",
    )
}

fn decision_id(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    r.matching(
        value,
        Text::ANY,
        |id| is_numbered(id, "d"),
        "/^d[1-9][0-9]*$/",
    )
}

fn finding_id(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    r.matching(
        value,
        Text::ANY,
        |id| is_numbered(id, "f"),
        "/^f[1-9][0-9]*$/",
    )
}

fn source(r: &mut Reader, value: Option<&Value>) -> Option<RecordSource> {
    let d = r.object(value)?;
    let forge = word(r, d, "forge", SourceForge::WORDS);
    let repo = line(r, d, "repo", Text::ID);
    let number = r.field(d, "number", |r, v| r.int(v, POSITIVE));
    let reporter = line(r, d, "reporter", Text::ID);
    let reporter_role = r.field(d, "reporterRole", |r, v| {
        r.optional(v, |r, v| r.choice(v, REPORTER_ROLES))
    });
    let external = r.field(d, "external", Reader::boolean);
    let backlog = r.field(d, "backlog", Reader::boolean);
    let adopted = r.field(d, "adopted", |r, v| {
        r.optional(v, |r, v| {
            let d = r.object(v)?;
            Some(Adopted {
                pr: r.field(d, "pr", |r, v| r.int(v, POSITIVE))?,
            })
        })
    });
    let readiness = optional_line(r, d, "readiness", Text::FILLED);
    let alert = optional_line(r, d, "alert", Text::FILLED);
    Some(RecordSource {
        forge: forge?,
        repo: repo?,
        number: number?,
        reporter: reporter?,
        reporter_role: reporter_role?,
        external: external?,
        backlog: backlog?,
        adopted: adopted?,
        readiness: readiness?,
        alert: alert?,
    })
}

pub fn read_verify_by(r: &mut Reader, value: Option<&Value>) -> Option<VerifyBy> {
    let d = r.object(value)?;
    let (kind, how) = (
        word(r, d, "kind", VerifyKind::WORDS),
        line(r, d, "how", text(200)),
    );
    Some(VerifyBy {
        kind: kind?,
        how: how?,
    })
}

fn criterion(r: &mut Reader, value: Option<&Value>) -> Option<Criterion> {
    let d = r.object(value)?;
    let id = r.field(d, "id", read_criterion_id);
    let wording = line(r, d, "text", text(160));
    let verify = r.field(d, "verify", read_verify_by);
    let status = word(r, d, "status", CriterionStatus::WORDS);
    let proof = r.field(d, "proof", |r, v| r.texts(v, 0, None, Text::ID));
    Some(Criterion {
        id: id?,
        text: wording?,
        verify: verify?,
        status: status?,
        proof: proof?,
    })
}

fn dropped(r: &mut Reader, value: Option<&Value>) -> Option<DroppedCriterion> {
    let d = r.object(value)?;
    let id = r.field(d, "id", read_criterion_id);
    let (wording, note) = (
        line(r, d, "text", text(160)),
        line(r, d, "note", up_to(1000)),
    );
    Some(DroppedCriterion {
        id: id?,
        text: wording?,
        note: note?,
    })
}

pub fn read_risk(r: &mut Reader, value: Option<&Value>) -> Option<Risk> {
    let d = r.object(value)?;
    let door = word(r, d, "door", Door::WORDS);
    let (areas, rollback) = (
        lines(r, d, "areas", 5, Text::ID),
        line(r, d, "rollback", text(200)),
    );
    Some(Risk {
        door: door?,
        areas: areas?,
        rollback: rollback?,
    })
}

pub fn read_relation(r: &mut Reader, value: Option<&Value>) -> Option<ProposedRelation> {
    let d = r.object(value)?;
    let kind = word(r, d, "type", RelationKind::WORDS);
    let ticket = r.field(d, "ticket", |r, v| r.int(v, POSITIVE));
    let reason = line(r, d, "reason", text(160));
    Some(ProposedRelation {
        kind: kind?,
        ticket: ticket?,
        reason: reason?,
    })
}

fn option(r: &mut Reader, value: Option<&Value>) -> Option<DecisionOption> {
    let d = r.object(value)?;
    let (id, label) = (line(r, d, "id", Text::ID), line(r, d, "label", text(80)));
    let preview = optional_line(r, d, "preview", text(PREVIEW_MAX));
    Some(DecisionOption {
        id: id?,
        label: label?,
        preview: preview?,
    })
}

fn decision(r: &mut Reader, value: Option<&Value>) -> Option<Decision> {
    let mark = r.mark();
    let d = r.object(value)?;
    let id = r.field(d, "id", decision_id);
    let question = line(r, d, "question", text(200));
    let options = r.field(d, "options", |r, v| r.list(v, 2, Some(4), option));
    let recommended = line(r, d, "recommended", Text::ID);
    let answer = optional_line(r, d, "answer", Text::ID);
    let own = optional_line(r, d, "text", text(300));
    let part = optional_line(r, d, "part", text(20));
    let why = optional_line(r, d, "why", text(300));
    let by = r.field(d, "by", |r, v| {
        r.optional(v, |r, v| r.choice(v, DecidedBy::WORDS))
    });
    let at = r.field(d, "at", |r, v| r.optional(v, Reader::instant));
    let sound = r.sound_since(mark);
    let read = Decision {
        id: id?,
        question: question?,
        options: options?,
        recommended: recommended?,
        answer: answer?,
        text: own?,
        part: part?,
        why: why?,
        by: by?,
        at: at?,
    };
    if sound {
        decision_rules(r, &read);
    }
    Some(read)
}

fn decision_rules(r: &mut Reader, d: &Decision) {
    let is_option = |id: &str| d.options.iter().any(|option| option.id == id);
    if !is_option(&d.recommended) {
        r.issue_at(&["recommended"], "must be the id of one of the options");
    }
    let own = d.answer.as_deref() == Some(OWN_ANSWER);
    if d.answer
        .as_deref()
        .is_some_and(|answer| answer != OWN_ANSWER && !is_option(answer))
    {
        r.issue_at(&["answer"], "must be the id of one of the options");
    }
    if own != d.text.is_some() {
        r.issue_at(&["text"], "is given with the own answer and only then");
    }
    let given = [d.answer.is_some(), d.by.is_some(), d.at.is_some()]
        .iter()
        .filter(|given| **given)
        .count();
    if given != 0 && given != 3 {
        r.issue_at(
            &["answer"],
            "answer, by and at are given together or not at all",
        );
    }
}

pub fn read_finding(r: &mut Reader, value: Option<&Value>) -> Option<Finding> {
    let d = r.object(value)?;
    let id = r.field(d, "id", finding_id);
    let axis = word(r, d, "axis", Axis::WORDS);
    let wording = line(r, d, "text", text(300));
    let evidence = r.field(d, "evidence", |r, v| {
        let d = r.object(v)?;
        let (kind, pointer) = (
            word(r, d, "kind", EvidenceKind::WORDS),
            line(r, d, "pointer", text(200)),
        );
        Some(Evidence {
            kind: kind?,
            pointer: pointer?,
        })
    });
    let status = word(r, d, "status", FindingStatus::WORDS);
    let follow_up = r.field(d, "followUp", |r, v| r.optional(v, Reader::boolean));
    Some(Finding {
        id: id?,
        axis: axis?,
        text: wording?,
        evidence: evidence?,
        status: status?,
        follow_up: follow_up?,
    })
}

pub fn read_state_row(r: &mut Reader, value: Option<&Value>) -> Option<StateRow> {
    let d = r.object(value)?;
    let step = line(r, d, "step", text(80));
    let outcome = word(r, d, "outcome", StateOutcome::WORDS);
    let test = line(r, d, "test", text(160));
    Some(StateRow {
        step: step?,
        outcome: outcome?,
        test: test?,
    })
}

pub fn read_changes(r: &mut Reader, value: Option<&Value>) -> Option<Vec<Change>> {
    r.list(value, 0, Some(5), |r, v| {
        let d = r.object(v)?;
        let (wording, tag) = (
            line(r, d, "text", text(160)),
            word(r, d, "tag", ChangeTag::WORDS),
        );
        Some(Change {
            text: wording?,
            tag: tag?,
        })
    })
}

/// The outline of the built shape: absent and `null` both read as none.
#[allow(clippy::option_option)]
pub fn read_outline(r: &mut Reader, value: Option<&Value>) -> Option<Option<String>> {
    or_default(r, value, |r, v| {
        r.nullable(v, |r, v| r.text(v, up_to(OUTLINE_MAX)))
    })
}

fn result(r: &mut Reader, value: Option<&Value>) -> Option<ResultSummary> {
    let d = r.object(value)?;
    let changes = r.field(d, "changes", read_changes);
    let walkthrough = lines(r, d, "walkthrough", 5, text(160));
    let not_verified = lines(r, d, "notVerified", 5, text(160));
    let outline = r.field(d, "outline", read_outline);
    let cost = r.field(d, "cost", |r, v| {
        let d = r.object(v)?;
        let usd = r.field(d, "usd", |r, v| r.number(v, COUNT));
        let runs = r.field(d, "runs", |r, v| r.int(v, COUNT));
        let minutes = r.field(d, "minutes", |r, v| r.int(v, COUNT));
        Some(Cost {
            usd: usd?,
            runs: runs?,
            minutes: minutes?,
        })
    });
    Some(ResultSummary {
        changes: changes?,
        walkthrough: walkthrough?,
        not_verified: not_verified?,
        outline: outline?,
        cost: cost?,
    })
}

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

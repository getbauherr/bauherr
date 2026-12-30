use serde_json::Value;

use super::{
    Adopted, Axis, Change, ChangeTag, Cost, Criterion, CriterionStatus, DecidedBy, Decision,
    DecisionOption, Door, DroppedCriterion, Evidence, EvidenceKind, Finding, FindingStatus,
    OUTLINE_MAX, PREVIEW_MAX, ProposedRelation, RecordSource, RelationKind, ResultSummary, Risk,
    SourceForge, StateOutcome, StateRow, VerifyBy, VerifyKind,
};
use crate::decisions::OWN_ANSWER;
use crate::events::CommentRole;
use crate::limits::read::{Bound, Fields, Reader, Text, is_numbered};

pub(super) const REPORTER_ROLES: &[(&str, CommentRole)] = &[
    ("bauherr", CommentRole::Bauherr),
    ("product-owner", CommentRole::ProductOwner),
];
pub(super) const POSITIVE: &[Bound] = &[Bound::Above(0)];
pub(super) const COUNT: &[Bound] = &[Bound::Min(0)];

/// A trimmed text of 1 to `max` characters.
pub const fn text(max: usize) -> Text {
    Text::ID.max(max)
}

pub(super) const fn up_to(max: usize) -> Text {
    Text {
        trim: true,
        min: 0,
        max: Some(max),
    }
}

pub(super) fn word<T: Copy>(
    r: &mut Reader,
    d: &Fields,
    key: &str,
    options: &[(&str, T)],
) -> Option<T> {
    r.field(d, key, |r, v| r.choice(v, options))
}

pub(super) fn line(r: &mut Reader, d: &Fields, key: &str, rule: Text) -> Option<String> {
    r.field(d, key, |r, v| r.text(v, rule))
}

#[allow(clippy::option_option)]
pub(super) fn optional_line(
    r: &mut Reader,
    d: &Fields,
    key: &str,
    rule: Text,
) -> Option<Option<String>> {
    r.field(d, key, |r, v| r.optional(v, |r, v| r.text(v, rule)))
}

pub(super) fn lines(
    r: &mut Reader,
    d: &Fields,
    key: &str,
    max: usize,
    rule: Text,
) -> Option<Vec<String>> {
    r.field(d, key, |r, v| r.texts(v, 0, Some(max), rule))
}

pub(super) fn or_default<T: Default>(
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

pub(super) fn decision_id(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    r.matching(
        value,
        Text::ANY,
        |id| is_numbered(id, "d"),
        "/^d[1-9][0-9]*$/",
    )
}

pub(super) fn finding_id(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    r.matching(
        value,
        Text::ANY,
        |id| is_numbered(id, "f"),
        "/^f[1-9][0-9]*$/",
    )
}

pub(super) fn source(r: &mut Reader, value: Option<&Value>) -> Option<RecordSource> {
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

pub(super) fn criterion(r: &mut Reader, value: Option<&Value>) -> Option<Criterion> {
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

pub(super) fn dropped(r: &mut Reader, value: Option<&Value>) -> Option<DroppedCriterion> {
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

pub(super) fn option(r: &mut Reader, value: Option<&Value>) -> Option<DecisionOption> {
    let d = r.object(value)?;
    let (id, label) = (line(r, d, "id", Text::ID), line(r, d, "label", text(80)));
    let preview = optional_line(r, d, "preview", text(PREVIEW_MAX));
    Some(DecisionOption {
        id: id?,
        label: label?,
        preview: preview?,
    })
}

pub(super) fn decision(r: &mut Reader, value: Option<&Value>) -> Option<Decision> {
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

pub(super) fn decision_rules(r: &mut Reader, d: &Decision) {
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

pub(super) fn result(r: &mut Reader, value: Option<&Value>) -> Option<ResultSummary> {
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

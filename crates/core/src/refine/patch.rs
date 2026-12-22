use serde::Serialize;
use serde_json::Value;

use super::refs::{display_ref, ref_label, step_ref};
use crate::events::{Mark, MarkKind, MarkPart};
use crate::limits::HTML_MAX_BYTES;
use crate::limits::is_js_space;
use crate::limits::read::{Bound, Fields, Reader, Text};
use crate::record::guard::RecordPatch;
use crate::record::schema::{
    Criterion, CriterionStatus, Plan, Risk, TicketRecord, VerifyBy, read_criterion_id, read_risk,
    read_verify_by,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewCriterion {
    pub text: String,
    pub verify: VerifyBy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CriterionChange {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<VerifyBy>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CriteriaPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add: Option<Vec<NewCriterion>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<Vec<CriterionChange>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<Vec<String>>,
}

/// A new text for the item at a position, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemChange {
    pub n: i64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ListPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<Vec<ItemChange>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<Vec<i64>>,
}

/// What the model may change of a Brief; a key that is absent stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BriefPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<Risk>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub criteria: Option<CriteriaPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<ListPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out_of_scope: Option<ListPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mockup: Option<String>,
}

impl BriefPatch {
    pub const fn is_empty(&self) -> bool {
        self.goal.is_none()
            && self.risk.is_none()
            && self.criteria.is_none()
            && self.plan.is_none()
            && self.out_of_scope.is_none()
            && self.mockup.is_none()
    }

    #[must_use]
    pub fn without_mockup(self) -> Self {
        Self {
            mockup: None,
            ..self
        }
    }
}

const LINE: Text = Text::ID.max(160);
const POSITION: &[Bound] = &[Bound::Min(1), Bound::Max(7)];

fn is_html_start(html: &str) -> bool {
    let lower = html.trim_start_matches(is_js_space).to_ascii_lowercase();
    ["<!doctype html", "<html"].iter().any(|start| {
        lower
            .strip_prefix(start)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|next| is_js_space(next) || next == '>')
    })
}

fn positions(r: &mut Reader, value: Option<&Value>) -> Option<Vec<i64>> {
    r.list(value, 0, Some(7), |r, v| r.int(v, POSITION))
}

fn list_patch(r: &mut Reader, value: Option<&Value>) -> Option<ListPatch> {
    let d = r.object(value)?;
    let add = r.field(d, "add", |r, v| {
        r.optional(v, |r, v| r.texts(v, 0, Some(3), LINE))
    });
    let change = r.field(d, "change", |r, v| {
        r.optional(v, |r, v| {
            r.list(v, 0, Some(7), |r, v| {
                let d = r.object(v)?;
                let n = r.field(d, "n", |r, v| r.int(v, POSITION));
                let text = r.field(d, "text", |r, v| r.text(v, LINE));
                Some(ItemChange { n: n?, text: text? })
            })
        })
    });
    let remove = r.field(d, "remove", |r, v| r.optional(v, positions));
    Some(ListPatch {
        add: add?,
        change: change?,
        remove: remove?,
    })
}

fn criteria_patch(r: &mut Reader, value: Option<&Value>) -> Option<CriteriaPatch> {
    let d = r.object(value)?;
    let add = r.field(d, "add", |r, v| {
        r.optional(v, |r, v| {
            r.list(v, 0, Some(3), |r, v| {
                let d = r.object(v)?;
                let text = r.field(d, "text", |r, v| r.text(v, LINE));
                let verify = r.field(d, "verify", read_verify_by);
                Some(NewCriterion {
                    text: text?,
                    verify: verify?,
                })
            })
        })
    });
    let change = r.field(d, "change", |r, v| {
        r.optional(v, |r, v| {
            r.list(v, 0, Some(7), |r, v| {
                let d = r.object(v)?;
                let id = r.field(d, "id", read_criterion_id);
                let text = r.field(d, "text", |r, v| r.optional(v, |r, v| r.text(v, LINE)));
                let verify = r.field(d, "verify", |r, v| r.optional(v, read_verify_by));
                Some(CriterionChange {
                    id: id?,
                    text: text?,
                    verify: verify?,
                })
            })
        })
    });
    let remove = r.field(d, "remove", |r, v| {
        r.optional(v, |r, v| r.list(v, 0, Some(7), read_criterion_id))
    });
    Some(CriteriaPatch {
        add: add?,
        change: change?,
        remove: remove?,
    })
}

pub(super) fn read_patch(r: &mut Reader, d: &Fields) -> Option<BriefPatch> {
    let goal = r.field(d, "goal", |r, v| {
        r.optional(v, |r, v| r.text(v, Text::ID.max(300)))
    });
    let risk = r.field(d, "risk", |r, v| r.optional(v, read_risk));
    let criteria = r.field(d, "criteria", |r, v| r.optional(v, criteria_patch));
    let plan = r.field(d, "plan", |r, v| r.optional(v, list_patch));
    let out_of_scope = r.field(d, "outOfScope", |r, v| r.optional(v, list_patch));
    let mockup = r.field(d, "mockup", |r, v| {
        r.optional(v, |r, v| {
            r.matching(
                v,
                Text::ANY.max(HTML_MAX_BYTES),
                is_html_start,
                "must be a complete HTML page",
            )
        })
    });
    Some(BriefPatch {
        goal: goal?,
        risk: risk?,
        criteria: criteria?,
        plan: plan?,
        out_of_scope: out_of_scope?,
        mockup: mockup?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PatchRefused(pub String);

/// The record fields a patch writes, the marks it leaves and the mockup page it brings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    pub fields: RecordPatch,
    pub marks: Vec<Mark>,
    pub mockup: Option<String>,
}

fn mark(part: MarkPart, reference: &str, kind: MarkKind, old: Option<&str>) -> Mark {
    Mark {
        part,
        reference: reference.to_owned(),
        kind,
        old: old.map(str::to_owned),
    }
}

fn next_criterion_id<'a>(criteria: impl Iterator<Item = &'a Criterion>) -> String {
    let top = criteria
        .map(|criterion| criterion.id[1..].parse::<u64>().unwrap_or(0))
        .max()
        .unwrap_or(0);
    format!("c{}", top + 1)
}

fn known<'a>(criteria: &'a [Criterion], id: &str) -> Result<&'a Criterion, PatchRefused> {
    criteria
        .iter()
        .find(|criterion| criterion.id == id)
        .ok_or_else(|| {
            PatchRefused(format!(
                "{id} is not a criterion of this Brief: name an existing criterion."
            ))
        })
}

fn criteria_of(
    current: &[Criterion],
    patch: &CriteriaPatch,
) -> Result<(Vec<Criterion>, Vec<Mark>), PatchRefused> {
    let changes = patch.change.as_deref().unwrap_or_default();
    let removals = patch.remove.as_deref().unwrap_or_default();
    let mut marks = Vec::new();
    let mut next: Vec<Criterion> = current
        .iter()
        .map(|criterion| {
            let Some(change) = changes.iter().find(|change| change.id == criterion.id) else {
                return criterion.clone();
            };
            marks.push(mark(
                MarkPart::Criteria,
                &criterion.id,
                MarkKind::Changed,
                Some(&criterion.text),
            ));
            Criterion {
                text: change
                    .text
                    .clone()
                    .unwrap_or_else(|| criterion.text.clone()),
                verify: change
                    .verify
                    .clone()
                    .unwrap_or_else(|| criterion.verify.clone()),
                ..criterion.clone()
            }
        })
        .collect();
    for change in changes {
        known(current, &change.id)?;
    }
    for id in removals {
        let old = &known(current, id)?.text;
        marks.push(mark(MarkPart::Criteria, id, MarkKind::Removed, Some(old)));
    }
    next.retain(|criterion| !removals.contains(&criterion.id));
    for added in patch.add.as_deref().unwrap_or_default() {
        let id = next_criterion_id(current.iter().chain(next.iter()));
        marks.push(mark(MarkPart::Criteria, &id, MarkKind::Added, None));
        next.push(Criterion {
            id,
            text: added.text.clone(),
            verify: added.verify.clone(),
            status: CriterionStatus::Open,
            proof: Vec::new(),
        });
    }
    Ok((next, marks))
}

fn items_of(
    current: &[String],
    patch: &ListPatch,
    part: MarkPart,
) -> Result<(Vec<String>, Vec<Mark>), PatchRefused> {
    let changes = patch.change.as_deref().unwrap_or_default();
    let mut removed: Vec<i64> = Vec::new();
    for n in patch.remove.as_deref().unwrap_or_default() {
        if !removed.contains(n) {
            removed.push(*n);
        }
    }
    let len = i64::try_from(current.len()).unwrap_or(i64::MAX);
    let named = removed.iter().chain(changes.iter().map(|change| &change.n));
    if let Some(n) = named.into_iter().find(|n| **n > len) {
        return Err(PatchRefused(format!(
            "Item {n} of {part} does not exist: name an existing item."
        )));
    }
    let plan = part == MarkPart::Plan;
    let mut marks = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    for (index, text) in current.iter().enumerate() {
        let n = i64::try_from(index + 1).unwrap_or(i64::MAX);
        if removed.contains(&n) {
            marks.push(mark(
                part,
                &format!("{part}-removed-{n}"),
                MarkKind::Removed,
                Some(text),
            ));
            continue;
        }
        let change = changes.iter().find(|change| change.n == n);
        kept.push(change.map_or_else(|| text.clone(), |change| change.text.clone()));
        if change.is_some() {
            let reference = if plan {
                step_ref(kept.len())
            } else {
                "out".to_owned()
            };
            marks.push(mark(part, &reference, MarkKind::Changed, Some(text)));
        }
    }
    let added = patch.add.as_deref().unwrap_or_default();
    for index in 0..added.len() {
        let reference = if plan {
            step_ref(kept.len() + index + 1)
        } else {
            "out".to_owned()
        };
        marks.push(mark(part, &reference, MarkKind::Added, None));
    }
    kept.extend(added.iter().cloned());
    Ok((kept, marks))
}

/// Applies a patch to the Brief: goal, criteria, plan, outline, risk, in that order; the first refusal wins.
pub fn apply_brief_patch(
    record: &TicketRecord,
    patch: &BriefPatch,
) -> Result<Applied, PatchRefused> {
    let mut applied = Applied {
        mockup: patch.mockup.clone(),
        ..Applied::default()
    };
    if let Some(goal) = patch.goal.as_ref().filter(|goal| **goal != record.goal) {
        applied.fields.goal = Some(goal.clone());
        applied.marks.push(mark(
            MarkPart::Goal,
            "goal",
            MarkKind::Changed,
            Some(&record.goal),
        ));
    }
    if let Some(criteria) = &patch.criteria {
        let (next, marks) = criteria_of(&record.criteria, criteria)?;
        applied.fields.criteria = Some(next);
        applied.marks.extend(marks);
    }
    if let Some(plan) = &patch.plan {
        let (steps, marks) = items_of(&record.plan.steps, plan, MarkPart::Plan)?;
        applied.fields.plan = Some(Plan { steps });
        applied.marks.extend(marks);
    }
    if let Some(outline) = &patch.out_of_scope {
        let (next, marks) = items_of(&record.out_of_scope, outline, MarkPart::Out)?;
        applied.fields.out_of_scope = Some(next);
        applied.marks.extend(marks);
    }
    if let Some(risk) = &patch.risk {
        let old = record.risk.as_ref().map(|risk| risk.rollback.as_str());
        applied.fields.risk = Some(Some(risk.clone()));
        applied
            .marks
            .push(mark(MarkPart::Risk, "risk", MarkKind::Changed, old));
    }
    if applied.mockup.is_some() {
        applied
            .marks
            .push(mark(MarkPart::Mockups, "mockups", MarkKind::Changed, None));
    }
    Ok(applied)
}

/// The marks as lines for the change list: `Changed: Goal`, `Added: C4`, `Removed: Plan step 2`.
pub fn changes_of(marks: &[Mark]) -> Vec<String> {
    marks
        .iter()
        .map(|entry| {
            let verb = match entry.kind {
                MarkKind::Changed => "Changed",
                MarkKind::Added => "Added",
                MarkKind::Removed => "Removed",
            };
            format!(
                "{verb}: {}",
                ref_label(&display_ref(entry.part, &entry.reference))
            )
        })
        .collect()
}

/// The distinct references of the marks that are not removals.
pub fn refs_of(marks: &[Mark]) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    for entry in marks.iter().filter(|entry| entry.kind != MarkKind::Removed) {
        if !refs.contains(&entry.reference) {
            refs.push(entry.reference.clone());
        }
    }
    refs
}

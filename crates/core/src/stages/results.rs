use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::limits::read::{Bound, Fields, Issue, Reader, Text, words};
use crate::record::schema::{
    Change, CriterionStatus, DecisionOption, Finding, PREVIEW_MAX, ProposedRelation, RecordType,
    Risk, SHAPE_MAX, StateRow, VerifyBy, read_changes, read_criterion_id, read_finding,
    read_outline, read_relation, read_risk, read_state_row, read_verify_by, text,
};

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfCheck {
    pub criterion: String,
    pub status: CriterionStatus,
    pub pointer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Built {
    pub pr: i64,
    pub head_sha: String,
    pub patch_id: String,
    pub self_check: Vec<SelfCheck>,
    pub handoff: String,
    pub addressed: Vec<String>,
}

/// The pull request or Ticket that already covers the work, as `#<number>`, and the evidence for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoneElsewhere {
    pub by: String,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BuildResult {
    Built(Built),
    #[serde(rename_all = "camelCase")]
    AlreadyDone {
        already_done: DoneElsewhere,
    },
}

const SELF_STATUSES: &[(&str, CriterionStatus)] = &[
    ("met", CriterionStatus::Met),
    ("partial", CriterionStatus::Partial),
    ("missing", CriterionStatus::Missing),
];

fn built(r: &mut Reader, d: &Fields) -> Option<BuildResult> {
    let self_check = |r: &mut Reader, v: Option<&Value>| {
        let d = r.object(v)?;
        let criterion = r.field(d, "criterion", read_criterion_id);
        let (status, pointer) = (
            word(r, d, "status", SELF_STATUSES),
            line(r, d, "pointer", text(200)),
        );
        Some(SelfCheck {
            criterion: criterion?,
            status: status?,
            pointer: pointer?,
        })
    };
    let finding_id = |r: &mut Reader, v: Option<&Value>| {
        r.matching(
            v,
            Text::ANY,
            |id| crate::limits::read::is_numbered(id, "f"),
            "/^f[1-9][0-9]*$/",
        )
    };
    let pr = r.field(d, "pr", |r, v| r.int(v, POSITIVE));
    let (head_sha, patch_id) = (
        line(r, d, "headSha", text(100)),
        line(r, d, "patchId", text(100)),
    );
    let checked = r.field(d, "selfCheck", |r, v| r.list(v, 0, Some(7), self_check));
    let handoff = line(r, d, "handoff", text(1200));
    let addressed = r.field(d, "addressed", |r, v| {
        or_default(r, v, |r, v| r.list(v, 0, Some(20), finding_id))
    });
    Some(BuildResult::Built(Built {
        pr: pr?,
        head_sha: head_sha?,
        patch_id: patch_id?,
        self_check: checked?,
        handoff: handoff?,
        addressed: addressed?,
    }))
}

fn already_done(r: &mut Reader, d: &Fields) -> Option<BuildResult> {
    let numbered = |by: &str| crate::limits::read::is_numbered(by, "#");
    let done = r.field(d, "alreadyDone", |r, v| {
        let d = r.object(v)?;
        let by = r.field(d, "by", |r, v| {
            r.matching(
                v,
                Text::ANY,
                numbered,
                "name the covering pull request or Ticket as #<number>",
            )
        });
        let evidence = line(r, d, "evidence", text(600));
        Some(DoneElsewhere {
            by: by?,
            evidence: evidence?,
        })
    });
    Some(BuildResult::AlreadyDone {
        already_done: done?,
    })
}

/// Reads the first shape that fits; when none does, the issues of the one that got furthest.
pub(super) fn build(raw: &Value) -> Result<BuildResult, Vec<Issue>> {
    let mut branches = vec![whole(raw, built), whole(raw, already_done)];
    if let Some(index) = branches.iter().position(|(read, _)| read.is_ok()) {
        return branches.swap_remove(index).0;
    }
    let reach = |branch: &(Result<BuildResult, Vec<Issue>>, bool)| match &branch.0 {
        Err(issues) => issues
            .iter()
            .map(|issue| issue.path.len())
            .min()
            .unwrap_or(0),
        Ok(_) => 0,
    };
    let sound: Vec<usize> = (0..2).filter(|index| branches[*index].1).collect();
    let chosen = match sound.as_slice() {
        [only] => *only,
        _ => usize::from(reach(&branches[1]) > reach(&branches[0])),
    };
    branches.swap_remove(chosen).0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewResult {
    pub head_sha: String,
    pub patch_id: String,
    pub findings: Vec<Finding>,
}

pub(super) fn review(raw: &Value) -> Result<ReviewResult, Vec<Issue>> {
    let read = |r: &mut Reader, d: &Fields| {
        let (head_sha, patch_id) = (
            line(r, d, "headSha", Text::ID),
            line(r, d, "patchId", Text::ID),
        );
        let findings = r.field(d, "findings", |r, v| r.list(v, 0, Some(20), read_finding));
        Some(ReviewResult {
            head_sha: head_sha?,
            patch_id: patch_id?,
            findings: findings?,
        })
    };
    whole(raw, read).0
}

words! {
    pub enum VerifyVerdict {
        Pass = "pass",
        Changes = "changes",
    }
}

/// What the verifier found for one criterion; `waived` is not for it to say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedCriterion {
    pub id: String,
    pub status: CriterionStatus,
    pub proof: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyResult {
    pub head_sha: String,
    pub patch_id: String,
    pub criteria: Vec<VerifiedCriterion>,
    pub findings: Vec<Finding>,
    pub verdict: VerifyVerdict,
    pub changes: Vec<Change>,
    pub walkthrough: Vec<String>,
    pub not_verified: Vec<String>,
    pub outline: Option<String>,
}

const VERIFIED_STATUSES: &[(&str, CriterionStatus)] = &[
    ("open", CriterionStatus::Open),
    ("met", CriterionStatus::Met),
    ("partial", CriterionStatus::Partial),
    ("missing", CriterionStatus::Missing),
];

pub(super) fn verify(raw: &Value) -> Result<VerifyResult, Vec<Issue>> {
    let criterion = |r: &mut Reader, v: Option<&Value>| {
        let d = r.object(v)?;
        let id = r.field(d, "id", read_criterion_id);
        let status = word(r, d, "status", VERIFIED_STATUSES);
        let proof = r.field(d, "proof", |r, v| r.texts(v, 0, None, Text::ID));
        Some(VerifiedCriterion {
            id: id?,
            status: status?,
            proof: proof?,
        })
    };
    let read = |r: &mut Reader, d: &Fields| {
        let (head_sha, patch_id) = (
            line(r, d, "headSha", Text::ID),
            line(r, d, "patchId", Text::ID),
        );
        let criteria = r.field(d, "criteria", |r, v| r.list(v, 0, Some(7), criterion));
        let findings = r.field(d, "findings", |r, v| r.list(v, 0, Some(20), read_finding));
        let verdict = word(r, d, "verdict", VerifyVerdict::WORDS);
        let changes = r.field(d, "changes", read_changes);
        let walkthrough = lines(r, d, "walkthrough", 5, text(160));
        let not_verified = lines(r, d, "notVerified", 5, text(160));
        let outline = r.field(d, "outline", read_outline);
        Some(VerifyResult {
            head_sha: head_sha?,
            patch_id: patch_id?,
            criteria: criteria?,
            findings: findings?,
            verdict: verdict?,
            changes: changes?,
            walkthrough: walkthrough?,
            not_verified: not_verified?,
            outline: outline?,
        })
    };
    whole(raw, read).0
}

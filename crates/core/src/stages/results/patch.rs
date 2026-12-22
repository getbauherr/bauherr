use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{POSITIVE, line, lines, or_default, whole, word};
use crate::limits::read::{Fields, Issue, Reader, Text, words};
use crate::record::schema::{
    Change, CriterionStatus, Finding, read_changes, read_criterion_id, read_finding, read_outline,
    text,
};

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
pub(in crate::stages) fn build(raw: &Value) -> Result<BuildResult, Vec<Issue>> {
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

pub(in crate::stages) fn review(raw: &Value) -> Result<ReviewResult, Vec<Issue>> {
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

pub(in crate::stages) fn verify(raw: &Value) -> Result<VerifyResult, Vec<Issue>> {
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

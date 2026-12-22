//! The gate a verdict passes before it is recorded: every refusal names the rule, the cause and the fix.

use serde::Deserialize;

use super::pairs::{Shot, pair_problems, pairs_of};
use crate::limits::js_trim;
use crate::record::schema::{Criterion, CriterionStatus, Finding, TicketRecord, VerifyKind};
use crate::stages::{Problem, ReviewResult, VerifiedCriterion, VerifyResult, VerifyVerdict};
use crate::state::Checks;

pub const CHECKS_FIX: &str = "wait for green checks, or mark it open";
pub const UNPROVEN_FIX: &str = "attach proof or name a finding";
const UNPROVEN_WHY: &str = "changes with no finding and no missing or partial criterion";

/// What the store knows about the run, the pull request and the proofs of the record.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateFacts {
    pub build_claimed_by: Option<String>,
    pub verify_held_by: Option<String>,
    pub patch: Option<GatePatch>,
    pub head_commit: Option<String>,
    pub checks: Checks,
    pub proof_ids: Vec<String>,
    pub failed_proof_ids: Vec<String>,
    pub screens: Vec<String>,
    pub shots: Vec<Shot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatePatch {
    pub id: String,
    pub head_sha: String,
}

struct Claim<'a> {
    head_sha: &'a str,
    patch_id: &'a str,
    findings: &'a [Finding],
    facts: &'a GateFacts,
}

struct Input<'a> {
    result: &'a VerifyResult,
    record: &'a TicketRecord,
    facts: &'a GateFacts,
}

type Rule = fn(&Input) -> Vec<Problem>;
type ReviewRule = fn(&Claim) -> Vec<Problem>;

fn refusal(rule: &str, path: impl Into<String>, message: &str) -> Problem {
    Problem {
        path: path.into(),
        message: format!("Gate {rule}: {message}"),
    }
}

fn author(claim: &Claim) -> Vec<Problem> {
    let facts = claim.facts;
    if facts.build_claimed_by.is_some() && facts.build_claimed_by == facts.verify_held_by {
        vec![refusal(
            "author",
            "",
            "this session built the patch, and a verdict needs a non-author: release the run.",
        )]
    } else {
        Vec::new()
    }
}

fn stale_patch(claim: &Claim) -> Vec<Problem> {
    let latest = |patch: &GatePatch| patch.id == claim.patch_id && patch.head_sha == claim.head_sha;
    if claim.facts.patch.as_ref().is_some_and(latest) {
        return Vec::new();
    }
    vec![refusal(
        "stale-patch",
        "patchId",
        "the result is not for the latest patch: verify the patch of the record.",
    )]
}

fn head_moved(claim: &Claim) -> Vec<Problem> {
    if claim.facts.head_commit.as_deref() == Some(claim.head_sha) {
        return Vec::new();
    }
    vec![refusal(
        "head-moved",
        "headSha",
        "the pull request head is not headSha: re-read it and verify that commit.",
    )]
}

fn evidence(claim: &Claim) -> Vec<Problem> {
    let missing = |finding: &&Finding| js_trim(&finding.evidence.pointer).is_empty();
    let refused = |finding: &Finding| {
        let id = &finding.id;
        let message =
            format!("{id} has no evidence pointer: add a failing test or a reproduction.");
        refusal("evidence", format!("findings.{id}"), &message)
    };
    claim.findings.iter().filter(missing).map(refused).collect()
}

fn claims(criterion: &VerifiedCriterion) -> bool {
    matches!(
        criterion.status,
        CriterionStatus::Met | CriterionStatus::Partial
    )
}

fn per_criterion(
    input: &Input,
    rule: &str,
    refused: impl Fn(&VerifiedCriterion) -> bool,
    message: impl Fn(&VerifiedCriterion) -> String,
) -> Vec<Problem> {
    let problem = |c: &VerifiedCriterion| refusal(rule, format!("criteria.{}", c.id), &message(c));
    input
        .result
        .criteria
        .iter()
        .filter(|c| refused(c))
        .map(problem)
        .collect()
}

fn checks(input: &Input) -> Vec<Problem> {
    let state = input.facts.checks;
    if matches!(state, Checks::Passed | Checks::None) {
        return Vec::new();
    }
    let machine = |c: &VerifiedCriterion| {
        let kind = input
            .record
            .criteria
            .iter()
            .find(|criterion| criterion.id == c.id)
            .map(|c| c.verify.kind);
        claims(c) && matches!(kind, Some(VerifyKind::Test | VerifyKind::Command))
    };
    per_criterion(input, "checks", machine, |c| {
        format!(
            "{} is verified by a test or command but the checks are {state}: {CHECKS_FIX}.",
            c.id
        )
    })
}

fn proof(input: &Input) -> Vec<Problem> {
    let known = |id: &String| input.facts.proof_ids.contains(id);
    let unproven =
        |c: &VerifiedCriterion| claims(c) && (c.proof.is_empty() || !c.proof.iter().all(known));
    per_criterion(input, "proof", unproven, |c| {
        format!(
            "{} is {} without a proof of this record: attach a proof and name its id.",
            c.id, c.status
        )
    })
}

fn failed_proof(input: &Input) -> Vec<Problem> {
    let failed = |c: &VerifiedCriterion| {
        claims(c)
            && c.proof
                .iter()
                .any(|id| input.facts.failed_proof_ids.contains(id))
    };
    per_criterion(input, "proof", failed, |c| {
        let status = c.status;
        format!(
            "{} is {status} on a command that exited with an error: fix the cause as a finding, or mark it open.",
            c.id
        )
    })
}

fn known(input: &Input) -> Vec<Problem> {
    let unknown = |c: &VerifiedCriterion| {
        !input
            .record
            .criteria
            .iter()
            .any(|criterion| criterion.id == c.id)
    };
    per_criterion(input, "criterion", unknown, |c| {
        format!("{} is not a criterion of the record: use its ids.", c.id)
    })
}

fn live_findings<'a>(record: &'a TicketRecord, result: &'a VerifyResult) -> Vec<&'a Finding> {
    let all: Vec<&Finding> = record.findings.iter().chain(&result.findings).collect();
    let mut latest: Vec<&Finding> = Vec::new();
    for finding in &all {
        if !latest.iter().any(|known| known.id == finding.id) {
            latest.push(
                all.iter()
                    .rfind(|other| other.id == finding.id)
                    .copied()
                    .unwrap_or(finding),
            );
        }
    }
    latest
        .into_iter()
        .filter(|finding| finding.is_live())
        .collect()
}

fn unproven(input: &Input) -> Vec<Problem> {
    if input.result.verdict != VerifyVerdict::Changes {
        return Vec::new();
    }
    let broken = |c: &VerifiedCriterion| {
        matches!(
            c.status,
            CriterionStatus::Missing | CriterionStatus::Partial
        )
    };
    if !live_findings(input.record, input.result).is_empty()
        || input.result.criteria.iter().any(broken)
    {
        return Vec::new();
    }
    vec![refusal(
        "unproven",
        "verdict",
        &format!("{UNPROVEN_WHY}: {UNPROVEN_FIX}."),
    )]
}

fn verdict(input: &Input) -> Vec<Problem> {
    if input.result.verdict != VerifyVerdict::Pass {
        return Vec::new();
    }
    let status_of = |c: &Criterion| {
        input
            .result
            .criteria
            .iter()
            .find(|verified| verified.id == c.id)
            .map_or(c.status, |verified| verified.status)
    };
    let unsettled = |c: &&Criterion| {
        matches!(
            status_of(c),
            CriterionStatus::Open | CriterionStatus::Partial | CriterionStatus::Missing
        )
    };
    let unmet = input
        .record
        .criteria
        .iter()
        .filter(unsettled)
        .map(|c| c.id.as_str());
    let live = live_findings(input.record, input.result);
    let parts: Vec<&str> = unmet
        .chain(live.iter().map(|finding| finding.id.as_str()))
        .collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let message = format!(
        "pass while {} are not settled: answer changes, or settle them.",
        parts.join(", ")
    );
    vec![refusal("verdict", "verdict", &message)]
}

fn pairs(input: &Input) -> Vec<Problem> {
    if !input.record.visible || input.result.verdict != VerifyVerdict::Pass {
        return Vec::new();
    }
    pair_problems(
        &pairs_of(&input.facts.screens, &input.facts.shots),
        &input.result.head_sha,
    )
    .into_iter()
    .map(|problem| {
        refusal(
            "pairs",
            format!("screens.{}", problem.screen),
            &problem.message,
        )
    })
    .collect()
}

fn claim_of<'a>(input: &Input<'a>) -> Claim<'a> {
    let result = input.result;
    Claim {
        head_sha: &result.head_sha,
        patch_id: &result.patch_id,
        findings: &result.findings,
        facts: input.facts,
    }
}

const RULES: [Rule; 11] = [
    |input| author(&claim_of(input)),
    |input| stale_patch(&claim_of(input)),
    |input| head_moved(&claim_of(input)),
    checks,
    proof,
    failed_proof,
    known,
    |input| evidence(&claim_of(input)),
    unproven,
    verdict,
    pairs,
];

const REVIEW_RULES: [ReviewRule; 4] = [author, stale_patch, head_moved, evidence];

/// The refusals of a verify result; none means the verdict is accepted.
pub fn gate(result: &VerifyResult, record: &TicketRecord, facts: &GateFacts) -> Vec<Problem> {
    let input = Input {
        result,
        record,
        facts,
    };
    RULES.iter().flat_map(|rule| rule(&input)).collect()
}

/// The refusals of a review result; none means the findings are accepted.
pub fn review_gate(result: &ReviewResult, facts: &GateFacts) -> Vec<Problem> {
    let claim = Claim {
        head_sha: &result.head_sha,
        patch_id: &result.patch_id,
        findings: &result.findings,
        facts,
    };
    REVIEW_RULES.iter().flat_map(|rule| rule(&claim)).collect()
}

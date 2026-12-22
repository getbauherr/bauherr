use super::{
    Applied, ApplyContext, BriefResult, BuildResult, Effect, IntakeOutcome, IntakeResult,
    ReviewResult, VerifyResult, VerifyVerdict,
};
use crate::events::{AppEvent, CloseReason, Closed};
use crate::record::guard::{RecordError, RecordPatch};
use crate::record::schema::{
    Criterion, CriterionStatus, Decision, Finding, FindingStatus, Plan, RecordType, ResultSummary,
    TicketRecord, merge_findings,
};

fn closing(result: &IntakeResult, reason: Closed, forge: CloseReason, auto_close: bool) -> Applied {
    let cite = result
        .duplicate_of
        .map(|number| format!(" of #{number}"))
        .unwrap_or_default();
    let body = format!("Closing as {}{cite}: {}", result.outcome, result.reason);
    closed(result, reason, body, forge, auto_close)
}

fn closed(
    result: &IntakeResult,
    reason: Closed,
    body: String,
    forge: CloseReason,
    auto_close: bool,
) -> Applied {
    let mut effects = vec![Effect::Question { body }];
    if auto_close {
        effects.push(Effect::Close { reason: forge });
    }
    Applied {
        patch: kind_patch(result),
        events: vec![AppEvent::IntakeClosed { reason }],
        effects,
    }
}

fn kind_patch(result: &IntakeResult) -> RecordPatch {
    RecordPatch {
        kind: Some(result.kind),
        ..RecordPatch::default()
    }
}

pub(super) fn intake(result: &IntakeResult, context: &ApplyContext) -> Applied {
    let auto_close = context.config.auto_close;
    let event = |event| Applied {
        patch: kind_patch(result),
        events: vec![event],
        effects: Vec::new(),
    };
    match result.outcome {
        IntakeOutcome::Accepted if result.kind == RecordType::Question => {
            let body = format!("Answer: {}", result.reason);
            closed(
                result,
                Closed::Answered,
                body,
                CloseReason::Completed,
                auto_close,
            )
        }
        IntakeOutcome::Accepted => event(AppEvent::IntakeAccepted {}),
        IntakeOutcome::Disputed => event(AppEvent::IntakeDisputed {}),
        IntakeOutcome::NeedsInfo => {
            let round = context.state.reporter.rounds + 1;
            let body = context
                .texts
                .questions_body(round, result.questions.as_deref().unwrap_or_default());
            Applied {
                effects: vec![Effect::Question { body }],
                ..event(AppEvent::IntakeAsked { round })
            }
        }
        IntakeOutcome::Duplicate => closing(
            result,
            Closed::Duplicate,
            CloseReason::Duplicate,
            auto_close,
        ),
        IntakeOutcome::NotPlanned => closing(
            result,
            Closed::NotPlanned,
            CloseReason::NotPlanned,
            auto_close,
        ),
        IntakeOutcome::NotABug => {
            closing(result, Closed::NotABug, CloseReason::NotPlanned, auto_close)
        }
    }
}

pub(super) fn brief(result: &BriefResult, run_id: i64) -> Applied {
    let criterion = |(index, criterion): (usize, &super::BriefCriterion)| Criterion {
        id: format!("c{}", index + 1),
        text: criterion.text.clone(),
        verify: criterion.verify.clone(),
        status: CriterionStatus::Open,
        proof: Vec::new(),
    };
    let decision = |(index, decision): (usize, &super::BriefDecision)| Decision {
        id: format!("d{}", index + 1),
        question: decision.question.clone(),
        options: decision.options.clone(),
        recommended: decision.recommended.clone(),
        answer: None,
        text: None,
        part: None,
        why: None,
        by: None,
        at: None,
    };
    let patch = RecordPatch {
        goal: Some(result.goal.clone()),
        criteria: Some(result.criteria.iter().enumerate().map(criterion).collect()),
        dropped: Some(Vec::new()),
        constraints: Some(result.constraints.clone()),
        out_of_scope: Some(result.out_of_scope.clone()),
        visible: Some(result.visible),
        risk: Some(Some(result.risk.clone())),
        decisions: Some(result.decisions.iter().enumerate().map(decision).collect()),
        plan: Some(Plan {
            steps: result.plan.clone(),
        }),
        relations: Some(result.relations.clone()),
        shape: Some(result.shape.clone()),
        flow: Some(result.flow.clone()),
        state_table: Some(result.state_table.clone()),
        ..RecordPatch::default()
    };
    Applied {
        patch,
        events: vec![AppEvent::BriefSubmitted {
            run_id: run_id.to_string(),
        }],
        effects: Vec::new(),
    }
}

pub(super) fn build(
    record: &TicketRecord,
    result: &BuildResult,
    run_id: i64,
) -> Result<Applied, RecordError> {
    let run_id = run_id.to_string();
    let built = match result {
        BuildResult::Built(built) => built,
        BuildResult::AlreadyDone { already_done } => {
            let (by, evidence) = (already_done.by.clone(), already_done.evidence.clone());
            let asked = AppEvent::QuestionAsked {
                reason: "already-done".to_owned(),
                options: vec!["close-as-done".to_owned(), "re-run-build".to_owned()],
                text: Some(format!("Close #{} as done by {by}?", record.source.number)),
                suggestion: None,
            };
            let events = vec![
                AppEvent::BuildAlreadyDone {
                    run_id,
                    by,
                    evidence,
                },
                asked,
            ];
            return Ok(Applied {
                events,
                ..Applied::default()
            });
        }
    };
    let mut checked: Vec<&str> = built
        .self_check
        .iter()
        .map(|entry| entry.criterion.as_str())
        .collect();
    let mut wanted: Vec<&str> = record
        .criteria
        .iter()
        .map(|criterion| criterion.id.as_str())
        .collect();
    checked.sort_unstable();
    wanted.sort_unstable();
    if checked != wanted {
        let ids = wanted.join(", ");
        return Err(RecordError::InvalidPatch(format!(
            "selfCheck must have one entry per criterion ({ids}): fix the list."
        )));
    }
    let known = |id: &String| record.findings.iter().any(|finding| finding.id == *id);
    let unknown: Vec<&str> = built
        .addressed
        .iter()
        .filter(|id| !known(id))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        let ids = unknown.join(", ");
        return Err(RecordError::InvalidPatch(format!(
            "addressed names findings the record does not have ({ids}): fix the ids."
        )));
    }
    let fixing = |finding: &Finding| {
        let addressed =
            built.addressed.contains(&finding.id) && finding.status == FindingStatus::Open;
        Finding {
            status: if addressed {
                FindingStatus::Fixing
            } else {
                finding.status
            },
            ..finding.clone()
        }
    };
    let patch = RecordPatch {
        handoff: Some(built.handoff.clone()),
        findings: Some(record.findings.iter().map(fixing).collect()),
        ..RecordPatch::default()
    };
    let submitted = AppEvent::BuildSubmitted {
        run_id,
        patch_id: built.patch_id.clone(),
        head_sha: built.head_sha.clone(),
        pr: built.pr,
    };
    Ok(Applied {
        patch,
        events: vec![submitted],
        effects: Vec::new(),
    })
}

pub(super) fn review(record: &TicketRecord, result: &ReviewResult, run_id: i64) -> Applied {
    let open = result
        .findings
        .iter()
        .filter(|finding| finding.status == FindingStatus::Open)
        .count();
    let submitted = AppEvent::ReviewSubmitted {
        run_id: run_id.to_string(),
        patch_id: result.patch_id.clone(),
        head_sha: result.head_sha.clone(),
        findings: i64::try_from(open).unwrap_or(i64::MAX),
    };
    let patch = RecordPatch {
        findings: Some(merge_findings(record, &result.findings)),
        ..RecordPatch::default()
    };
    Applied {
        patch,
        events: vec![submitted],
        effects: Vec::new(),
    }
}

pub(super) fn verify(
    record: &TicketRecord,
    result: &VerifyResult,
    run_id: i64,
    context: &ApplyContext,
) -> Applied {
    let (run_id, patch_id, head_sha) = (
        run_id.to_string(),
        result.patch_id.clone(),
        result.head_sha.clone(),
    );
    let passed = result.verdict == VerifyVerdict::Pass;
    let verified = |criterion: &Criterion| match result
        .criteria
        .iter()
        .find(|entry| entry.id == criterion.id)
    {
        Some(entry) => Criterion {
            status: entry.status,
            proof: entry.proof.clone(),
            ..criterion.clone()
        },
        None => criterion.clone(),
    };
    let criteria: Vec<Criterion> = record.criteria.iter().map(verified).collect();
    let findings = merge_findings(record, &result.findings);
    let adopted_patch = context
        .state
        .patch
        .as_ref()
        .filter(|_| context.state.adopted && !passed);
    let effects = adopted_patch
        .map(|patch| Effect::Review {
            pr: patch.pr,
            body: context.texts.review_text(&head_sha, &findings, &criteria),
        })
        .into_iter()
        .collect();
    let summary = ResultSummary {
        changes: result.changes.clone(),
        walkthrough: result.walkthrough.clone(),
        not_verified: result.not_verified.clone(),
        outline: result.outline.clone(),
        cost: record
            .result
            .as_ref()
            .map(|result| result.cost)
            .unwrap_or_default(),
    };
    let event = if passed {
        AppEvent::VerifyPassed {
            run_id,
            patch_id,
            head_sha,
        }
    } else {
        AppEvent::VerifyChanges { run_id, patch_id }
    };
    let patch = RecordPatch {
        criteria: Some(criteria),
        findings: Some(findings),
        result: Some(Some(summary)),
        ..RecordPatch::default()
    };
    Applied {
        patch,
        events: vec![event],
        effects,
    }
}

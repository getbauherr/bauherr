//! What an agent hands in for a queued role.

use super::{Rig, criterion, decision, option, risk};
use crate::clock::{Clock, SystemClock};
use crate::store::runs::{Finish, finish_run};
use bauherr_core::decisions::verify_rounds_options;
use bauherr_core::events::{Actor, AppEvent, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordPatch;
use bauherr_core::record::schema::{Door, VerifyKind};
use serde_json::json;

const SEED_VERIFY_ROUNDS: i64 = 2;

/// What a run of one stage hands in.
pub(in crate::seed) enum Work {
    Accept,
    Brief {
        goal: &'static str,
        open: bool,
    },
    Build(u32),
    Review {
        patch: String,
        head: String,
    },
    Verify {
        patch: String,
        head: String,
        passed: bool,
    },
}

impl Work {
    pub(in crate::seed) fn review(n: u32) -> Self {
        Self::Review {
            patch: format!("p{n}"),
            head: format!("h{n}"),
        }
    }

    pub(in crate::seed) fn verify(n: u32, passed: bool) -> Self {
        Self::Verify {
            patch: format!("p{n}"),
            head: format!("h{n}"),
            passed,
        }
    }
}

impl Rig<'_> {
    async fn queued_role(&self, id: i64) -> anyhow::Result<Option<String>> {
        let role = sqlx::query_scalar(
            "SELECT role FROM stage_runs WHERE record_id = $1 AND status = 'queued'",
        )
        .bind(id)
        .fetch_optional(&self.db.pool)
        .await?;
        Ok(role)
    }

    /// Hands in the result of the queued run. A verify result first passes a queued review.
    pub async fn work(&self, id: i64, work: Work) -> anyhow::Result<()> {
        if let Work::Verify { patch, head, .. } = &work
            && self.queued_role(id).await?.as_deref() == Some("reviewer")
        {
            let review = Work::Review {
                patch: patch.clone(),
                head: head.clone(),
            };
            self.hand_in(id, review).await?;
        }
        self.hand_in(id, work).await
    }

    async fn hand_in(&self, id: i64, work: Work) -> anyhow::Result<()> {
        let role = match work {
            Work::Review { .. } => Role::Reviewer,
            Work::Verify { .. } => Role::Verifier,
            _ => Role::Builder,
        };
        let run = self.claim(id, role, "executor").await?.run;
        let run_id = run.id.to_string();
        let mut patch = RecordPatch::default();
        let (stage, result, event) = match work {
            Work::Accept => (
                Stage::Intake,
                json!({ "verdict": "accept" }),
                AppEvent::IntakeAccepted {},
            ),
            Work::Brief { goal, open } => {
                patch.goal = Some(goal.to_owned());
                patch.criteria = Some(
                    (1..=3)
                        .map(|n| {
                            criterion(n, &format!("criterion {n}"), VerifyKind::Test, "a test")
                        })
                        .collect(),
                );
                patch.risk = Some(Some(risk(Door::TwoWay, &[], "revert")));
                let ab = vec![option("a", "A", None), option("b", "B", None)];
                patch.decisions = Some(if open {
                    vec![decision("d1", "question 1", ab, "a")]
                } else {
                    Vec::new()
                });
                let result = json!({ "goal": goal, "open": open });
                (Stage::Brief, result, AppEvent::BriefSubmitted { run_id })
            }
            Work::Build(n) => {
                patch.handoff = Some(format!("built p{n}"));
                let result =
                    json!({ "patchId": format!("p{n}"), "headSha": format!("h{n}"), "pr": n });
                let event = AppEvent::BuildSubmitted {
                    run_id,
                    patch_id: format!("p{n}"),
                    head_sha: format!("h{n}"),
                    pr: i64::from(n),
                };
                (Stage::Build, result, event)
            }
            Work::Review {
                patch: patch_id,
                head,
            } => {
                let result = json!({ "patchId": patch_id, "headSha": head });
                let event = AppEvent::ReviewSubmitted {
                    run_id,
                    patch_id,
                    head_sha: head,
                    findings: 0,
                };
                (Stage::Verify, result, event)
            }
            Work::Verify {
                patch: patch_id,
                head,
                passed,
            } => {
                patch.handoff = Some(format!("verified {patch_id}"));
                let result = json!({ "passed": passed, "patchId": patch_id, "headSha": head });
                let event = if passed {
                    AppEvent::VerifyPassed {
                        run_id,
                        patch_id,
                        head_sha: head,
                    }
                } else {
                    AppEvent::VerifyChanges { run_id, patch_id }
                };
                (Stage::Verify, result, event)
            }
        };
        finish_run(
            &self.db.pool,
            run.id,
            Finish::Submitted(&result),
            SystemClock.now(),
        )
        .await?;
        if !patch.fields().is_empty() {
            self.edit(id, stage, patch).await?;
        }
        let failed = matches!(event, AppEvent::VerifyChanges { .. });
        self.append(id, event, Actor::Agent).await?;
        if failed {
            self.ask_after_rounds(id).await?;
        }
        self.advance(id).await
    }

    /// The seeded states stop after [`SEED_VERIFY_ROUNDS`] failed verifications, one before
    /// the factory would.
    async fn ask_after_rounds(&self, id: i64) -> anyhow::Result<()> {
        let rounds: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM events WHERE record_id = $1 AND type = 'verify.changes'",
        )
        .bind(id)
        .fetch_one(&self.db.pool)
        .await?;
        if rounds < SEED_VERIFY_ROUNDS {
            return Ok(());
        }
        let asked = AppEvent::QuestionAsked {
            reason: "verify-rounds".to_owned(),
            options: verify_rounds_options(false),
            text: None,
            suggestion: None,
        };
        self.append(id, asked, Actor::Factory).await
    }
}

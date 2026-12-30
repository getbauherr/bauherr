//! Runs, deploys, verifying, adopted pull requests and relations.

use super::super::engine::{Work, owned, risk};
use super::{Tickets, brief, findings, settled};
use crate::store::runs::{Finish, finish_run};
use bauherr_core::events::{Actor, AppEvent, Stage, StallReason, SuggestedChoice, Suggestion};
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordPatch;
use bauherr_core::record::schema::{
    Door, Evidence, EvidenceKind, Finding, FindingStatus, ProposedRelation, RecordType,
    RelationKind,
};

impl Tickets<'_> {
    pub(super) async fn runs(&mut self) -> anyhow::Result<()> {
        let queued = self.rig.until_brief(false).await?;
        let failed = self.rig.until_brief(false).await?;
        let long = format!("{}x", "unbroken".repeat(25));
        let claimed = self.rig.claim(failed, Role::Builder, "runner-seed").await?;
        self.rig
            .step(&claimed, &long, chrono::Duration::zero())
            .await?;
        let stopped = Finish::Failed("The build agent stopped.");
        finish_run(&self.db().pool, claimed.run.id, stopped, chrono::Utc::now()).await?;
        let handoff = RecordPatch {
            handoff: Some(long),
            ..RecordPatch::default()
        };
        self.rig.edit(failed, Stage::Build, handoff).await?;
        let quiet = self.rig.until_brief(false).await?;
        self.rig.claim(quiet, Role::Builder, "runner-seed").await?;
        self.titles.extend([
            (queued, "Build waiting for an agent".to_owned()),
            (failed, "Build that failed".to_owned()),
            (quiet, "Build that has not reported".to_owned()),
        ]);
        Ok(())
    }

    pub(super) async fn deploy_stalled(&mut self) -> anyhow::Result<()> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.rig.until_brief(false).await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        let deploy_checks = "UPDATE products SET deploy_checks = $2 WHERE id = $1";
        sqlx::query(deploy_checks)
            .bind(self.rig.product)
            .bind("deploy-staging")
            .execute(&self.db().pool)
            .await?;
        self.rig.patch(id, pr).await?;
        self.rig.work(id, Work::verify(pr, true)).await?;
        let stalled = AppEvent::ShipDeployStalled {
            reason: StallReason::Failed,
            checks: owned(&["deploy-staging"]),
        };
        self.rig.append(id, stalled, Actor::Factory).await?;
        self.rig.advance(id).await?;
        sqlx::query(deploy_checks)
            .bind(self.rig.product)
            .bind(None::<String>)
            .execute(&self.db().pool)
            .await?;
        self.titles
            .push((id, "Deploy that did not finish".to_owned()));
        Ok(())
    }

    pub(super) async fn verify_rounds(&mut self) -> anyhow::Result<()> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.rig.until_brief(false).await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        for n in [501, pr] {
            self.rig.patch(id, n).await?;
            self.rig.work(id, Work::verify(n, false)).await?;
        }
        let sentence =
            "I kept the chunked export and did not add the retry the verifier asks for. ";
        let handoff = RecordPatch {
            handoff: Some(format!("{}END", sentence.repeat(15))),
            ..RecordPatch::default()
        };
        self.rig.edit(id, Stage::Build, handoff).await?;
        let open = Finding {
            text: "A failed chunk is never retried, so a 200 MB export can stop halfway."
                .to_owned(),
            evidence: Evidence {
                kind: EvidenceKind::Test,
                pointer: "export.test.ts: retry".to_owned(),
            },
            status: FindingStatus::Open,
            ..findings().swap_remove(0)
        };
        let patch = RecordPatch {
            findings: Some(vec![open]),
            ..RecordPatch::default()
        };
        self.rig.edit(id, Stage::Verify, patch).await?;
        self.titles.push((id, "Review rounds used up".to_owned()));
        Ok(())
    }

    pub(super) async fn verify_question(&mut self) -> anyhow::Result<()> {
        self.pr += 1;
        let pr = self.pr;
        let id = self.rig.until_brief(false).await?;
        self.rig.patch(id, pr).await?;
        self.rig.work(id, Work::review(pr)).await?;
        let suggestion = Suggestion {
            choice: SuggestedChoice::DropCriteria,
            criteria: Some(owned(&["c2", "c3"])),
        };
        let question = "Should the progress criteria stay?";
        self.ask(
            id,
            question,
            &["Keep them", "Not sure"],
            Role::Verifier,
            Some(suggestion),
        )
        .await?;
        self.titles
            .push((id, "Verify question with a suggested drop".to_owned()));
        Ok(())
    }

    pub(super) async fn adopted(&mut self, pr: u32, passed: bool) -> anyhow::Result<i64> {
        let number = 3000 + i64::from(pr);
        let id = self
            .rig
            .create("acme/app", number, RecordType::Change, Some(i64::from(pr)))
            .await?
            .id;
        let (patch, head) = (format!("adopted:h{pr}"), format!("h{pr}"));
        let adopted = AppEvent::PullAdopted {
            pr: i64::from(pr),
            head_sha: head.clone(),
            patch_id: patch.clone(),
        };
        self.rig.append(id, adopted, Actor::Factory).await?;
        self.rig.advance(id).await?;
        self.rig
            .work(
                id,
                Work::Brief {
                    goal: "Fix it",
                    open: false,
                },
            )
            .await?;
        self.rig
            .edit(id, Stage::Brief, brief(vec![settled()]))
            .await?;
        self.rig.checks(id).await?;
        self.rig
            .work(
                id,
                Work::Verify {
                    patch,
                    head,
                    passed,
                },
            )
            .await?;
        if passed {
            self.verified(id).await?;
        }
        Ok(id)
    }

    pub(super) async fn relations_brief(
        &self,
        blocker: i64,
        parent: i64,
    ) -> anyhow::Result<RecordPatch> {
        let relation = |kind, ticket, reason: &str| ProposedRelation {
            kind,
            ticket,
            reason: reason.to_owned(),
        };
        Ok(RecordPatch {
            risk: Some(Some(risk(Door::OneWay, &["export"], "Restore a backup."))),
            relations: Some(vec![
                relation(
                    RelationKind::BlockedBy,
                    self.rig.number(blocker).await?,
                    "The export needs its storage first.",
                ),
                relation(
                    RelationKind::PartOf,
                    self.rig.number(parent).await?,
                    "It is one step of the export rework.",
                ),
            ]),
            ..brief(Vec::new())
        })
    }

    pub(super) async fn reported_steps(&self, id: i64) -> anyhow::Result<()> {
        let claimed = self.rig.claim(id, Role::Builder, "runner-seed").await?;
        let steps = [
            (35, "Started from record version 3."),
            (
                26,
                "Plan step 1 of 4: column labels moved to the language files.",
            ),
            (4, "Local checks passed: lint, build, 212 tests."),
            (0, "Plan step 3 of 4: screenshots of both report pages."),
        ];
        for (minutes, step) in steps {
            self.rig
                .step(&claimed, step, chrono::Duration::minutes(minutes))
                .await?;
        }
        Ok(())
    }
}
